Eleventh enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. The Linux 增强版 one-command installation no longer needs OpenSSL 3, so it works on Ubuntu 20.04, Debian 11 and systems without OpenSSL.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–10. No migration runs.
- The public status page, the official Linux agent, `/agent/{arch}`, its signature check and `install.sh` are unchanged.
- Nothing changes on any node because the hub is upgraded.

## Changed in this release

- **「Linux 增强版」 command: no OpenSSL needed.** custom.10's command ran the owner's bootstrap, which checks signatures with OpenSSL 3 and stopped on older systems ("需要 OpenSSL 3 或更新"). The command now runs this hub's own script, `/agent/custom/oneclick.sh`, rendered with the release the hub pins. It needs only curl and standard tools. The command is still one paste, and the download address and parameters are still single-quoted.
- **What the script checks, in order.** Each step runs only after the one before it passes. Any failure stops with nothing changed, and nothing weaker is tried instead.
  1. It installs only the pinned version, and refuses to downgrade a newer installed 增强版 agent, pointing to the update command instead.
  2. It downloads into a root-only staging directory whose parent directories are root-owned and writable by root alone.
  3. The manifest must match the **hub-pinned SHA-256**, never a value from the download source. Its layout, edition, architecture and version, both files' sizes and hashes, and the signature's size are checked.
  4. If 增强版 is already installed, **the installed agent verifies the release first**, with its own keys and downgrade rule, before any downloaded program runs.
  5. The release's own verifier, authenticated by the pinned hash, checks the Ed25519 signature.
  6. The verified installer runs with the pinned manifest hash as its anchor. Lifecycle behaviour is unchanged: fresh installs and switches from the official agent turn collection on, other installs keep the setting, and a failed install restores the previous state.
- **Versions.** Both download sources install the pinned version. A newer GitHub release is reached with the 更新 page's 增强版 command. The dialog shows which version each command installs.
- **Trust.** Like the official installation command, this command trusts the hub. For a fresh install or a switch from the official agent, the hub-pinned manifest hash is the anchor; CI verifies it against the owner's signature and build provenance before a hub is released. A hub compromised at run time could serve another script and hash, and the command does not protect against that. On a machine that already runs 增强版, the installed agent's verdict comes first.
- **Independent method.** It stays under **独立可信安装**, unchanged: your own saved bootstrap with the parameter line. It still needs OpenSSL 3. On older systems, verify the manifest on another machine and run the installer with `--manifest-sha256`.

## Compatibility

- **Needs only** root, `curl`, `sha256sum` and standard system tools, plus the system CA certificate store. TLS is verified as usual on every system; nothing disables or weakens it.
- **Works on** systems whose OpenSSL is older than 3 (Ubuntu 20.04, Debian 11) and on systems with no `openssl` at all (minimal Debian, Alpine), with systemd or OpenRC, on x86_64 and aarch64.
- **Refuses to start** if `/opt/monitor` is a symbolic link, or if `/`, `/opt` or `/opt/monitor` is not owned by root or can be written by others (root-owned directories with the sticky bit are accepted). The message names the directory. Nothing is changed.
- **Commands copied from custom.10** still work where OpenSSL 3 is present: `/agent/custom/bootstrap.sh` is still served, unchanged. On older systems, copy the command again from this hub.

## Known issues (fixed in the next agent release)

- After a successful install, the signed 1.3.0.2 installer's closing status block describes the machine as it was before the change. The installation itself is correct.
- The agent repository's `custom/LINUX.md` and the bootstrap's header comment describe only the independent method.

## Tested

- custom-ci on the released commit:
  - Rust and panel checks;
  - the lifecycle test (throwaway keys);
  - the `oneclick` matrix with the owner-signed releases, on the GitHub runner VMs (x86_64, aarch64) and, as compatibility tests, in containers with systemd or OpenRC: Ubuntu 20.04 and Debian 11 (OpenSSL 1.1.1), Ubuntu 24.04, Debian 12 without OpenSSL, Alpine (Ubuntu 20.04 and Alpine also on aarch64).
- Each oneclick case covers:
  - custom.10's command refused on OpenSSL 1.1;
  - fresh install and repeat without GitHub, connection confirmed in the hub;
  - collection off kept;
  - tampered script, manifest, signature, binary and installer refused;
  - 增强版 → official → failed start rolled back → 增强版;
  - the GitHub source;
  - custom 1.3.0.1 → 1.3.0.2 with the order of checks traced;
  - an installed agent's refusal stopping all downloaded code (traced);
  - no downgrade;
  - the text the real dialog copies, pasted verbatim.
- custom-build: binaries and images for amd64 and arm64, and each pinned manifest verified against the owner's signature and provenance.

## Test limitations

- Ubuntu 24.04 ran on real virtual machines (GitHub-hosted runners, x86_64 and aarch64). Ubuntu 20.04, Debian 11, Debian 12 without OpenSSL, and Alpine ran in privileged containers with their own init, on the runner's kernel. They test each system's tools, shell, curl, CA store and init, not a full VM. No real Ubuntu 20.04 or Debian 11 VM was available.
- Debian 11's packages came from archive.debian.org, because its support has ended.
- The case where an installed agent refuses the release used a stand-in for the installed binary, because no signed release exists that 1.3.0.2 would refuse. The trace shows that nothing downloaded ran.
- The verbatim copy of the real dialog's command installed and started the agent, but the hub could not see it connect: the test hub used a test certificate authority, which the agent's built-in trust roots do not include. Every other case confirmed the connection in the hub.
- The independent method was not changed and still needs OpenSSL 3.

## Agents in this release (unchanged from custom.9 and custom.10)

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2), SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2), signed offline with key `c826f2eb00a37af9`. No agent release was made for this change.

## Upgrade and rollback

A drop-in image change; see `custom/DEPLOYMENT.md`. Rolling back to custom.10 needs no restore: nodes are unaffected.
