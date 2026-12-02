//! Enhanced fork: one-command Windows installation.
//!
//! The hub carries a version-pinned Windows agent, embedded at build time by
//! `custom/build_windows_agent.rs` from what `scripts/windows-agent.sh`
//! verified against `windows-agent.pin`, and serves it to the nodes itself:
//! - `/agent/windows/x86_64` serves the executable.
//! - `/install.ps1` serves the installer with that executable's version and
//!   SHA-256 written in. The installer refuses any download that hashes
//!   differently.
//!
//! The embedded bytes are hashed again when first served. If they differ from
//! the build's record, nothing is served. Nothing is fetched at runtime, and
//! the official Linux agent's path (`/install.sh`, `/agent/{arch}`, its
//! signature check) is untouched. Both routes are public, like `/install.sh`:
//! they carry no secret, and the node token travels only in the command the
//! panel shows.

use std::sync::OnceLock;

use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Value};

/// The bundled agent, once verified.
pub struct Bundle {
    pub version: &'static str,
    pub sha256: &'static str,
    /// `release` (pinned to a published agent release) or `test` (a CI artifact).
    pub source: &'static str,
    bytes: &'static [u8],
}

#[cfg(windows_agent)]
fn embedded() -> Option<Bundle> {
    Some(Bundle {
        version: env!("WINDOWS_AGENT_VERSION"),
        sha256: env!("WINDOWS_AGENT_SHA256"),
        source: env!("WINDOWS_AGENT_SOURCE"),
        bytes: include_bytes!(env!("WINDOWS_AGENT_PATH")),
    })
}

#[cfg(not(windows_agent))]
fn embedded() -> Option<Bundle> {
    None
}

pub fn bundled() -> Option<&'static Bundle> {
    static VERIFIED: OnceLock<Option<Bundle>> = OnceLock::new();
    VERIFIED.get_or_init(|| embedded().and_then(verify)).as_ref()
}

fn verify(b: Bundle) -> Option<Bundle> {
    let got = sha256_hex(b.bytes);
    if got != b.sha256 || !is_x64_pe(b.bytes) {
        tracing::error!("the bundled Windows agent does not match its build record ({got}); not serving it");
        return None;
    }
    Some(b)
}

fn sha256_hex(data: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}

/// "MZ", and a PE header whose machine is x86-64.
fn is_x64_pe(b: &[u8]) -> bool {
    let at = |i: usize, n: usize| b.get(i..i + n);
    let Some(off) = at(0x3c, 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize) else {
        return false;
    };
    b.starts_with(b"MZ") && at(off, 4) == Some(b"PE\0\0") && at(off + 4, 2) == Some(&[0x64, 0x86])
}

fn none_bundled() -> Response {
    (StatusCode::NOT_FOUND, "this hub build carries no Windows agent\n").into_response()
}

pub async fn install_script() -> Response {
    let Some(b) = bundled() else { return none_bundled() };
    (
        [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")],
        script(b.version, b.sha256),
    )
        .into_response()
}

fn script(version: &str, sha256: &str) -> String {
    include_str!("../install.ps1").replace("__AGENT_VERSION__", version).replace("__AGENT_SHA256__", sha256)
}

pub async fn agent_binary() -> Response {
    let Some(b) = bundled() else { return none_bundled() };
    (
        [
            (header::CONTENT_TYPE, "application/octet-stream"),
            (header::CONTENT_DISPOSITION, "attachment; filename=\"monitor-agent.exe\""),
            (header::CACHE_CONTROL, "no-store"),
        ],
        b.bytes,
    )
        .into_response()
}

/// For `/api/version`: what the panel compares Windows nodes against.
pub fn version_info() -> Value {
    bundled().map_or(Value::Null, |b| json!({ "version": b.version, "source": b.source }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pe() -> Vec<u8> {
        let mut b = vec![0u8; 0x100];
        b[..2].copy_from_slice(b"MZ");
        b[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x84..0x86].copy_from_slice(&[0x64, 0x86]);
        b
    }

    #[test]
    fn only_a_matching_x64_executable_is_served() {
        let bytes: &'static [u8] = Box::leak(pe().into_boxed_slice());
        let sha: &'static str = Box::leak(sha256_hex(bytes).into_boxed_str());
        let bundle = |sha256, bytes| Bundle { version: "1.3.0.1", sha256, source: "test", bytes };
        assert!(verify(bundle(sha, bytes)).is_some());
        assert!(verify(bundle("00", bytes)).is_none(), "a hash other than the build's");
        let mut arm = pe();
        arm[0x84..0x86].copy_from_slice(&[0x64, 0xaa]);
        let arm: &'static [u8] = Box::leak(arm.into_boxed_slice());
        let arm_sha: &'static str = Box::leak(sha256_hex(arm).into_boxed_str());
        assert!(verify(bundle(arm_sha, arm)).is_none(), "not x86-64");
        assert!(!is_x64_pe(b"MZ"), "truncated");
    }

    #[test]
    fn the_script_carries_the_bundle_and_nothing_else() {
        let s = script("1.3.0.1", &"a".repeat(64));
        assert!(s.contains("$AgentVersion = '1.3.0.1'"));
        assert!(s.contains(&format!("$AgentSha256 = '{}'", "a".repeat(64))));
        assert!(!s.contains("__AGENT_"), "every placeholder filled");
        assert!(s.is_ascii(), "PowerShell 5.1 reads it in the console code page");
    }

    #[test]
    fn a_hub_built_without_a_pin_serves_none() {
        if embedded().is_none() {
            assert!(bundled().is_none());
            assert_eq!(version_info(), Value::Null);
        }
    }
}
