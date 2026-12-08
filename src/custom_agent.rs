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

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use tracing::warn;

use crate::{api, App, Shared};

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
        // The pinned release: custom-linux-v1.3.0.1, by the SHA-256 of each
        // published manifest.
        let p = pin().expect("custom-linux-agent.pin names a release");
        assert_eq!(p.tag, format!("custom-linux-v{}", p.version));
        assert_eq!(
            p.manifests,
            [
                "4b0f9f11bd0f4f5913da5dccdcbb00d47d073b40febcc800b95ca19dd3db359f".to_owned(),
                "ec0bc9e43a6130e14972c8992edb64d813a8bf6477d333b9dea54c4379151803".to_owned()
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
    fn only_release_file_names_are_served() {
        assert_eq!(classify("install-custom.sh"), Some(("x86_64", "installer")));
        assert_eq!(classify(&format!("{NAME}-aarch64.manifest.sig")), Some(("aarch64", "signature")));
        assert_eq!(classify("monitor-agent-x86_64-unknown-linux-musl"), None, "never the official name");
        assert_eq!(classify("../etc/passwd"), None);
    }
}
