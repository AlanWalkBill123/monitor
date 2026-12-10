Tenth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. The Linux 增强版 agent now installs with one command, as the official one does.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–9. No migration runs.
- The public status page, the official Linux agent, `/agent/{arch}`, its signature check and `install.sh` are unchanged.
- Nothing changes on any node because the hub is upgraded.

## Changed in this release

- **「Linux 增强版」 tab: an installation command.** Copy it, paste it into a root shell on the VPS, done; no saved bootstrap, snippet or second paste. It installs fresh (collection on), replaces the official agent (same node, collection on), or updates or reinstalls Linux 增强版 (collection setting kept), as before.
- **How it works.** The hub bundles the owner-reviewed bootstrap, byte for byte the agent repository's `scripts/custom-linux/bootstrap.sh` at the pinned release's commit (SHA-256 `55e5e4abd9411b1c4c0a6f52e0f660497abda25c73720ca584f58f0eb9d67a04`), and serves it at `/agent/custom/bootstrap.sh`. The command downloads it, refuses anything that does not hash to that value, and runs it with the node's parameters. The bootstrap then does everything it did before: it checks the release's Ed25519 signature with the production keys it carries, both files against the signed manifest, the architecture, edition and version, has an installed Linux 增强版 agent verify the release too (with its downgrade rule), and only then runs the signed installer. Both sources remain: Hub 中转 (no GitHub access needed) and GitHub.
- **Quoting.** The download address and the parameter line are single-quoted shell words; nothing in the hub's address or a token can act as shell syntax when the command is pasted.
- **Trust.** Like the official installation command, this command trusts the hub it comes from. A compromised hub could serve another bootstrap and write its hash into the command; the command does not protect against that. For deployments that must not depend on the hub, the dialog keeps the independent method under **独立可信安装** (collapsed): your own saved bootstrap, with the parameter line alone.

## Agents in this release (unchanged from custom.9)

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2), SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2), signed offline with key `c826f2eb00a37af9`; no agent release was made for this change.

## Known issues (fixed in the next agent release)

- After a successful install, the signed 1.3.0.2 installer's closing status block describes the machine as it was before the change (for example "agent: not installed" after a fresh install). The installation itself is correct, as the line before that block says.
- The agent repository's `custom/LINUX.md` and the bootstrap's header comment describe only the independent method.

Both are recorded in `custom/MAINTENANCE.md` ("Pending for the next agent release"); no agent release was made for them.

## Tested

- custom-ci on the released commit: Rust and panel checks, the lifecycle test (every install through the one command, plus the independent method), and the `oneclick` test with the owner-signed releases: fresh install and repeat with GitHub unreachable, collection off kept, tampered bootstrap, signature, binary and installer and missing files refused, 增强版 → official → (failed start rolled back) → 增强版, the GitHub source, custom 1.3.0.1 → 1.3.0.2, the text the real dialog copies pasted verbatim, and BusyBox ash.
- custom-build: binaries and images for amd64 and arm64, and the bundled bootstrap compared byte for byte with `custom-linux-v1.3.0.2`'s.

## Upgrade and rollback

A drop-in image change; see `custom/DEPLOYMENT.md`. Rolling back to custom.9 needs no restore: nodes are unaffected.
