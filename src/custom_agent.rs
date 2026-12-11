//! Enhanced fork (Phase 11): relays the custom Linux agent edition's release
//! files at `/agent/custom/<file>`, for nodes that cannot reach GitHub.
//!
//! The relay is a convenience, never the trust anchor. A node verifies each
//! manifest's Ed25519 signature with keys it obtained independently (compiled
//! into the installed edition, or for a first install, a key checked against
//! the owner's own fingerprint record), so a hub can withhold a release but cannot make a node accept
//! one. The hub still refuses to pass on anything but the release pinned in
//! `custom-linux-agent.pin`: each manifest by its SHA-256, each file by the
//! size and hash its manifest names, each binary by its ELF machine. The
//! official `/agent/{arch}` route, its key and `install.sh` are untouched.
//!
//! Phase 11.1.1: `/agent/custom/bootstrap.sh` serves the owner-reviewed
//! bootstrap (`custom-linux-bootstrap.sh`, byte-identical to the agent
//! repository's `scripts/custom-linux/bootstrap.sh` at the pinned release's
//! commit; custom-build checks this), so that the panel's 「Linux 增强版」 tab
//! can show one command, as the official tab does. That command trusts this
//! hub for the bootstrap it runs, as `install.sh` is trusted: it checks the
//! download against the SHA-256 written into it, which guards against a
//! truncated or altered transfer, not against a hub that is itself
//! compromised. Everything the bootstrap then checks -- the signed manifest,
//! the keys and fingerprints it carries, both files' hashes, the installed
//! agent's own verification and downgrade rule -- is unchanged. An owner who
//! keeps the bootstrap independently still runs it with the data line, and
//! then trusts nothing the hub serves.
//!
//! Phase 11.1.2: that bootstrap needs OpenSSL 3, which older systems (Ubuntu
//! 20.04, Debian 11) lack. The command now runs `/agent/custom/oneclick.sh`
//! instead: this hub's own script (`custom-linux-oneclick.sh`), rendered with
//! the pinned release, which anchors a first install on the pinned manifest
//! hash (CI verifies it against the owner's signature and provenance before a
//! hub is released), has an installed Linux 增强版 agent verify the release
//! before anything downloaded runs, then lets the release's own verifier
//! check the signature and runs its installer with `--manifest-sha256`. It
//! trusts this hub exactly as the bootstrap command did. The bootstrap is
//! still served, unchanged, for commands copied from custom.10.

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use tracing::warn;

use crate::{api, App, Shared};

// ---- Phase 11.1: what the fork has published, for the update page ----

/// The newest stable release of each of the fork's own agent editions on
/// GitHub: the custom Linux edition (`custom-linux-v*`) and the Windows agent
/// (`custom-v*`). Drafts, pre-releases and any other tag are left out, and the
/// two are never compared with each other or with the official agent: the
/// same number can name two editions. Empty where GitHub could not be read,
/// which the panel shows as unknown, never as up to date.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Published {
    read_at: i64,
    pub checked: bool,
    pub linux: String,
    pub windows: String,
}

static PUBLISHED: std::sync::Mutex<Published> = std::sync::Mutex::new(Published {
    read_at: 0,
    checked: false,
    linux: String::new(),
    windows: String::new(),
});

#[derive(serde::Deserialize)]
pub struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

fn four(v: &str) -> Option<Vec<u64>> {
    let p: Vec<&str> = v.split('.').collect();
    (p.len() == 4 && p.iter().all(|x| !x.is_empty() && x.len() <= 6 && x.bytes().all(|b| b.is_ascii_digit())))
        .then(|| p.iter().map(|x| x.parse().unwrap_or(0)).collect())
}

/// (custom Linux, Windows): the highest four-number version of each tag family.
pub fn newest(releases: &[Release]) -> (String, String) {
    let best = |prefix: &str| {
        releases
            .iter()
            .filter(|r| !r.draft && !r.prerelease)
            .filter_map(|r| r.tag_name.strip_prefix(prefix))
            .filter_map(|v| four(v).map(|n| (n, v.to_owned())))
            .max()
            .map(|(_, v)| v)
            .unwrap_or_default()
    };
    (best("custom-linux-v"), best("custom-v"))
}

/// Read as `/api/version` is, at most every six hours (ten minutes after a
/// failed lookup), and only when an administrator opens the panel.
pub async fn published(app: &App) -> Published {
    let now = chrono::Utc::now().timestamp();
    let cached = PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let holds = if cached.checked { 6 * 3600 } else { 600 };
    if cached.read_at != 0 && (0..holds).contains(&(now - cached.read_at)) {
        return cached;
    }
    let read = match fetch(app).await {
        Ok(list) => {
            let (linux, windows) = newest(&list);
            Published { read_at: now, checked: true, linux, windows }
        }
        Err(e) => {
            warn!("reading {REPO}'s releases failed: {e}");
            Published { read_at: now, ..Published::default() }
        }
    };
    *PUBLISHED.lock().unwrap_or_else(|e| e.into_inner()) = read.clone();
    read
}

async fn fetch(app: &App) -> reqwest::Result<Vec<Release>> {
    app.http
        .get(format!("https://api.github.com/repos/{REPO}/releases?per_page=100"))
        .header(header::USER_AGENT, "monitor-hub")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await
}

/// The update page's part of `/api/version`.
pub async fn versions(app: &App) -> serde_json::Value {
    let p = published(app).await;
    serde_json::json!({
        "checked": p.checked,
        "linux_latest": p.linux,
        "linux_relay": pin().map(|p| p.version),
        "linux_bootstrap": bootstrap().map(|_| BOOTSTRAP_SHA256),
        "linux_oneclick": oneclick().map(|o| o.sha256.as_str()),
        "windows_latest": p.windows,
    })
}

// ---- Phase 11.1.1: the bootstrap the one-command installation runs ----

const BOOTSTRAP: &[u8] = include_bytes!("../custom-linux-bootstrap.sh");
/// `custom-linux-bootstrap.sh`'s SHA-256, written into every installation
/// command. Changed only together with the file, after review.
pub const BOOTSTRAP_SHA256: &str = "55e5e4abd9411b1c4c0a6f52e0f660497abda25c73720ca584f58f0eb9d67a04";

/// The bundled bootstrap, if it hashes as recorded; otherwise nothing is
/// served and the panel offers no command.
pub fn bootstrap() -> Option<&'static [u8]> {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let ok = *OK.get_or_init(|| {
        let ok = sha256_hex(BOOTSTRAP) == BOOTSTRAP_SHA256;
        if !ok {
            tracing::error!("the bundled custom Linux bootstrap does not match its record; not serving it");
        }
        ok
    });
    ok.then_some(BOOTSTRAP)
}

// ---- Phase 11.1.2: the script the one-command installation runs ----

/// The one-command installation script (`custom-linux-oneclick.sh`), with the
/// pinned release filled in, and its SHA-256 for the panel's command.
pub struct Oneclick {
    pub text: String,
    pub sha256: String,
}

/// Fills `template` with `pin`: the version and each architecture's manifest
/// hash, the only release the script installs. Refuses a template whose
/// placeholders are not exactly those, each once.
pub fn render_oneclick(template: &str, pin: &Pin) -> Option<Oneclick> {
    let fills = [
        ("@PIN_VERSION@", pin.version.as_str()),
        ("@PIN_X86_64@", pin.manifests[0].as_str()),
        ("@PIN_AARCH64@", pin.manifests[1].as_str()),
    ];
    let mut text = template.to_owned();
    for (mark, value) in fills {
        if text.matches(mark).count() != 1 {
            return None;
        }
        text = text.replace(mark, value);
    }
    // Run as `sh -c "$(cat)"` after the hash check, which hashes it as
    // `printf '%s\n'` prints it: one final newline, no carriage return.
    (!text.contains("@PIN_")).then_some(())?;
    (text.ends_with('\n') && !text.ends_with("\n\n") && !text.contains('\r'))
        .then(|| Oneclick { sha256: sha256_hex(text.as_bytes()), text })
}

/// The rendered script, if a release is pinned.
pub fn oneclick() -> Option<&'static Oneclick> {
    static ONE: std::sync::OnceLock<Option<Oneclick>> = std::sync::OnceLock::new();
    ONE.get_or_init(|| render_oneclick(include_str!("../custom-linux-oneclick.sh"), &pin()?)).as_ref()
}

const REPO: &str = "AlanWalkBill123/agent";
const NAME: &str = "monitor-agent-custom";
const MAX_MANIFEST: usize = 4096;

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub version: String,
    pub tag: String,
    /// x86_64, aarch64.
    pub manifests: [String; 2],
}

pub fn parse_pin(text: &str) -> Option<Pin> {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('#'))?;
    let f: Vec<&str> = line.split_ascii_whitespace().collect();
    let [version, tag, x, a] = f[..] else { return None };
    let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    let digits = version.split('.').count() == 4
        && version.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    (digits && tag == format!("custom-linux-v{version}") && hex(x) && hex(a)).then(|| Pin {
        version: version.into(),
        tag: tag.into(),
        manifests: [x.into(), a.into()],
    })
}

pub fn pin() -> Option<Pin> {
    parse_pin(include_str!("../custom-linux-agent.pin"))
}

/// What a requested name is: (architecture, file kind). Only these names.
fn classify(file: &str) -> Option<(&'static str, &'static str)> {
    if file == "install-custom.sh" {
        return Some(("x86_64", "installer"));
    }
    for arch in ["x86_64", "aarch64"] {
        if file == format!("{NAME}-{arch}-unknown-linux-musl") {
            return Some((arch, "binary"));
        }
        if file == format!("{NAME}-{arch}.manifest") {
            return Some((arch, "manifest"));
        }
        if file == format!("{NAME}-{arch}.manifest.sig") {
            return Some((arch, "signature"));
        }
    }
    None
}

fn sha256_hex(b: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// The `file NAME SIZE SHA256` entry a manifest gives `name`.
fn entry<'a>(manifest: &'a str, name: &str) -> Option<(u64, &'a str)> {
    manifest.lines().filter_map(|l| l.strip_prefix("file ")).find_map(|l| {
        let mut f = l.split(' ');
        (f.next()? == name).then_some(())?;
        Some((f.next()?.parse().ok()?, f.next()?))
    })
}

/// Whether `body` may be relayed as `file`, given the pinned manifest text.
pub fn relayable(
    pin: &Pin,
    arch: &str,
    kind: &str,
    file: &str,
    manifest: &[u8],
    body: &[u8],
) -> Result<(), String> {
    let want = &pin.manifests[usize::from(arch == "aarch64")];
    if sha256_hex(manifest) != *want {
        return Err("the manifest does not match the one this hub pins".into());
    }
    let text = std::str::from_utf8(manifest).map_err(|_| "the manifest is not text".to_owned())?;
    match kind {
        "manifest" => Ok(()),
        "signature" if body.len() == 64 => Ok(()),
        "signature" => Err("the signature is not 64 bytes".into()),
        _ => {
            let (size, sha) = entry(text, file).ok_or("the manifest does not name this file")?;
            if body.len() as u64 != size || sha256_hex(body) != sha {
                return Err("the file does not match its manifest".into());
            }
            if kind == "binary" && !crate::built_for(body, arch) {
                return Err("the binary is not built for this architecture".into());
            }
            Ok(())
        }
    }
}

fn url(app: &App, tag: &str, file: &str) -> String {
    crate::proxied(app, format!("https://github.com/{REPO}/releases/download/{tag}/{file}"))
}

/// `GET /agent/custom/{file}`.
pub async fn relay(State(app): State<Shared>, Path(file): Path<String>) -> Response {
    if file == "bootstrap.sh" {
        return match bootstrap() {
            Some(b) => ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], b).into_response(),
            None => api::answer(StatusCode::NOT_FOUND, "this hub's bundled bootstrap failed its check"),
        };
    }
    if file == "oneclick.sh" {
        return match oneclick() {
            Some(o) => {
                ([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], o.text.clone()).into_response()
            }
            None => api::answer(StatusCode::NOT_FOUND, "this hub has no custom Linux agent release pinned"),
        };
    }
    let Some((arch, kind)) = classify(&file) else {
        return api::answer(StatusCode::NOT_FOUND, "unknown file");
    };
    let Some(pin) = pin() else {
        return api::answer(StatusCode::NOT_FOUND, "this hub has no custom Linux agent release pinned");
    };
    let Ok(Ok(permit)) = tokio::time::timeout(crate::RELAY_WAIT, crate::RELAY_GATE.acquire()).await else {
        return api::answer(StatusCode::SERVICE_UNAVAILABLE, "too many downloads in flight, try again");
    };
    let fetched = async {
        let manifest_name = format!("{NAME}-{arch}.manifest");
        let manifest =
            crate::fetch_asset(&app, &url(&app, &pin.tag, &manifest_name), "manifest", MAX_MANIFEST).await?;
        let body = if kind == "manifest" {
            manifest.clone()
        } else {
            let max = if kind == "signature" { 64 } else { crate::MAX_AGENT_BINARY };
            crate::fetch_asset(&app, &url(&app, &pin.tag, &file), kind, max).await?
        };
        relayable(&pin, arch, kind, &file, &manifest, &body).map(|()| body)
    };
    let result = tokio::time::timeout(crate::RELAY_HEAD, fetched).await;
    drop(permit);
    match result {
        Ok(Ok(body)) => ([(header::CONTENT_TYPE, "application/octet-stream")], body).into_response(),
        Ok(Err(refusal)) => {
            warn!("custom agent relay refused {file}: {refusal}");
            api::answer(StatusCode::BAD_GATEWAY, refusal)
        }
        Err(_) => api::answer(StatusCode::BAD_GATEWAY, "GitHub or the GitHub proxy was too slow"),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_newest_release_of_each_edition_and_nothing_else() {
        let r =
            |t: &str, draft: bool, pre: bool| super::Release { tag_name: t.into(), draft, prerelease: pre };
        let list = [
            r("custom-linux-v1.3.0.1", false, false),
            r("custom-linux-v1.3.0.10", false, false),
            r("custom-linux-v1.3.0.9", false, false),
            r("custom-linux-v1.4.0.1", true, false),
            r("custom-linux-v1.4.0.2", false, true),
            r("custom-linux-v1.4.0-test", false, false),
            r("custom-v1.3.0.2", false, false),
            r("custom-v1.10.0.1", false, false),
            r("custom-v1.11.0.1", false, true),
            r("v9.9.9", false, false),
            r("custom-v1.6.0.8", false, false),
        ];
        // Numbers, not text: 1.3.0.10 after 1.3.0.9; 1.10 after 1.6.
        assert_eq!(super::newest(&list), ("1.3.0.10".into(), "1.10.0.1".into()));
        assert_eq!(super::newest(&[]), (String::new(), String::new()));
        // Across an upstream change with the revision reset.
        let list = [r("custom-linux-v1.3.0.9", false, false), r("custom-linux-v1.4.0.1", false, false)];
        assert_eq!(super::newest(&list).0, "1.4.0.1");
    }

    use super::*;

    fn manifest(bin: &[u8], inst: &[u8]) -> String {
        format!(
            "monitor-agent-manifest 1\nname {NAME}\nedition custom-linux\nversion 1.3.0.1\narch x86_64\n\
             file {NAME}-x86_64-unknown-linux-musl {} {}\nfile install-custom.sh {} {}\n\
             commit {}\nbuilt 2026-12-08T00:00:00Z\nkey 0123456789abcdef\n",
            bin.len(),
            sha256_hex(bin),
            inst.len(),
            sha256_hex(inst),
            "0".repeat(40)
        )
    }

    fn elf(machine: u16) -> Vec<u8> {
        let mut b = b"\x7fELF".to_vec();
        b.resize(18, 2);
        b.extend_from_slice(&machine.to_le_bytes());
        b.resize(256, 0);
        b
    }

    #[test]
    fn only_the_pinned_release_and_the_files_it_names_are_relayed() {
        let (bin, inst) = (elf(62), b"#!/bin/sh\n".to_vec());
        let m = manifest(&bin, &inst);
        let pin = Pin {
            version: "1.3.0.1".into(),
            tag: "custom-linux-v1.3.0.1".into(),
            manifests: [sha256_hex(m.as_bytes()), "0".repeat(64)],
        };
        let b = format!("{NAME}-x86_64-unknown-linux-musl");
        assert!(relayable(&pin, "x86_64", "binary", &b, m.as_bytes(), &bin).is_ok());
        assert!(relayable(&pin, "x86_64", "installer", "install-custom.sh", m.as_bytes(), &inst).is_ok());
        assert!(relayable(&pin, "x86_64", "manifest", "", m.as_bytes(), m.as_bytes()).is_ok());
        assert!(relayable(&pin, "x86_64", "signature", "", m.as_bytes(), &[0; 64]).is_ok());
        assert!(relayable(&pin, "x86_64", "signature", "", m.as_bytes(), &[0; 63]).is_err());
        let mut other = bin.clone();
        other[100] = 1;
        assert!(relayable(&pin, "x86_64", "binary", &b, m.as_bytes(), &other).is_err(), "altered binary");
        assert!(relayable(&pin, "x86_64", "installer", "install-custom.sh", m.as_bytes(), b"evil").is_err());
        let wrong = manifest(&elf(183), &inst);
        assert!(
            relayable(&pin, "x86_64", "manifest", "", wrong.as_bytes(), wrong.as_bytes()).is_err(),
            "unpinned manifest"
        );
        assert!(
            relayable(&pin, "aarch64", "manifest", "", m.as_bytes(), m.as_bytes()).is_err(),
            "pinned for the other arch"
        );
        // A manifest that names a binary for the other machine.
        let arm = elf(183);
        let m2 = manifest(&arm, &inst);
        let pin2 = Pin { manifests: [sha256_hex(m2.as_bytes()), "0".repeat(64)], ..pin };
        assert!(relayable(&pin2, "x86_64", "binary", &b, m2.as_bytes(), &arm).is_err());
    }

    #[test]
    fn the_pin_file_is_strict_and_empty_means_none() {
        // The pinned release: custom-linux-v1.3.0.2, by the SHA-256 of each
        // published manifest.
        let p = pin().expect("custom-linux-agent.pin names a release");
        assert_eq!((p.version.as_str(), p.tag.as_str()), ("1.3.0.2", "custom-linux-v1.3.0.2"));
        assert_eq!(
            p.manifests,
            [
                "efa3f8aca25c26ffdacf708afc9c14d5719ddc134d9784ce83cd659adc3b07e7".to_owned(),
                "64a5ee03f021cc5e84b8676e2f332dfab1e2e3174edda9f85aab48c83bdcdfe5".to_owned()
            ]
        );
        let x = "a".repeat(64);
        let ok = format!("# c\n1.3.0.1 custom-linux-v1.3.0.1 {x} {x}\n");
        assert!(parse_pin(&ok).is_some());
        assert!(
            parse_pin(&format!("1.3.0.1 custom-v1.3.0.1 {x} {x}")).is_none(),
            "the Windows tag namespace"
        );
        assert!(parse_pin(&format!("1.3.0 custom-linux-v1.3.0 {x} {x}")).is_none());
        assert!(parse_pin(&format!("1.3.0.1 custom-linux-v1.3.0.1 {x}")).is_none());
    }

    #[test]
    fn the_bundled_bootstrap_is_the_reviewed_one() {
        let b = bootstrap().expect("custom-linux-bootstrap.sh matches BOOTSTRAP_SHA256");
        let text = std::str::from_utf8(b).unwrap();
        // The owner's file as published: a here-document for a pasted `sh -s`,
        // whose inner lines the installation command runs.
        assert!(text.starts_with("sh -s <<'MONITOR_ENHANCED'\n"));
        assert!(text.ends_with("\nMONITOR_ENHANCED\n"));
        assert!(text.contains("c826f2eb00a37af989a771107b9675b4680e96d3deb7b73ae778b2d3fd724eda"));
        assert!(text.contains("c3c7c89d2a70568585d3a52cbcc72a070f30711a8a51ef4804abfd9cc4212a25"));
        assert!(!text.contains('\t'), "spaces only");
    }

    #[test]
    fn the_oneclick_script_carries_the_pinned_release() {
        let p = pin().expect("custom-linux-agent.pin names a release");
        let o = oneclick().expect("the one-command script renders with the pin");
        assert!(o.text.contains(&format!("PIN_VERSION='{}'", p.version)));
        assert!(o.text.contains(&format!("PIN_X86_64='{}'", p.manifests[0])));
        assert!(o.text.contains(&format!("PIN_AARCH64='{}'", p.manifests[1])));
        assert!(!o.text.contains("@PIN_"), "every placeholder filled");
        assert_eq!(o.sha256, sha256_hex(o.text.as_bytes()));
        assert!(!o.text.contains('\t') && !o.text.contains('\r'), "spaces only, no carriage return");
        assert!(o.text.ends_with("exit \"$rc\"\n"), "ends with one newline, as the command hashes it");
        // The anchor is the pinned hash, never one from the download; the
        // installed agent is asked before anything downloaded runs.
        let at = |s: &str| o.text.find(s).unwrap_or_else(|| panic!("{s} missing"));
        assert!(at("= \"$PIN\" ]") < at("\"$INSTALLED_BIN\" verify-release"));
        assert!(at("\"$INSTALLED_BIN\" verify-release") < at("\"$D/$B\" verify-release"));
        assert!(at("\"$D/$B\" verify-release") < at("sh \"$D/install-custom.sh\""));
        assert!(o.text.contains("--manifest-sha256 \"$PIN\""));
        assert!(!o.text.contains("openssl"), "no OpenSSL");
        let tmpl = include_str!("../custom-linux-oneclick.sh");
        assert!(render_oneclick(&tmpl.replace("@PIN_AARCH64@", "x"), &p).is_none(), "a placeholder missing");
        assert!(render_oneclick(&format!("{tmpl}@PIN_VERSION@\n"), &p).is_none(), "a placeholder twice");
        assert!(render_oneclick(&format!("{tmpl}\n"), &p).is_none(), "two final newlines");
    }

    #[test]
    fn only_release_file_names_are_served() {
        assert_eq!(classify("install-custom.sh"), Some(("x86_64", "installer")));
        assert_eq!(classify(&format!("{NAME}-aarch64.manifest.sig")), Some(("aarch64", "signature")));
        assert_eq!(classify("monitor-agent-x86_64-unknown-linux-musl"), None, "never the official name");
        assert_eq!(classify("../etc/passwd"), None);
    }
}
