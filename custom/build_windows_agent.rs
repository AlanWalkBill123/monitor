//! Enhanced fork, called from build.rs: embeds the Windows agent that
//! `scripts/windows-agent.sh` placed in `target/windows-agent/`, if any.
//!
//! Sets the `windows_agent` cfg and the version, the SHA-256 the script
//! verified, and the source (`release` from windows-agent.pin, or `test`).
//! `windows_install.rs` hashes the embedded bytes again at startup and serves
//! nothing if they differ.

use std::fs;
use std::process::Command;

pub fn main() {
    println!("cargo:rerun-if-changed=windows-agent.pin");
    println!("cargo:rerun-if-changed=target/windows-agent/pin");
    println!("cargo:rerun-if-changed=scripts/windows-agent.sh");
    println!("cargo:rustc-check-cfg=cfg(windows_agent)");

    match Command::new("sh").arg("scripts/windows-agent.sh").status() {
        Ok(status) if status.success() => {}
        Ok(status) => panic!("scripts/windows-agent.sh failed ({status}); see the message above"),
        Err(e) => panic!("could not run scripts/windows-agent.sh: {e}"),
    }

    let Ok(pin) = fs::read_to_string("target/windows-agent/pin") else { return };
    let fields: Vec<&str> = pin.split_whitespace().collect();
    let [version, sha256, source] = fields[..] else { panic!("target/windows-agent/pin is malformed") };
    let exe = fs::canonicalize("target/windows-agent/monitor-agent.exe").expect("the pinned Windows agent");
    println!("cargo:rerun-if-changed={}", exe.display());
    println!("cargo:rustc-cfg=windows_agent");
    println!("cargo:rustc-env=WINDOWS_AGENT_PATH={}", exe.display());
    println!("cargo:rustc-env=WINDOWS_AGENT_VERSION={version}");
    println!("cargo:rustc-env=WINDOWS_AGENT_SHA256={sha256}");
    println!("cargo:rustc-env=WINDOWS_AGENT_SOURCE={source}");
}
