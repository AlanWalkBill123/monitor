First enhanced Monitor Hub release on upstream **monitor-probe/monitor v1.6.1**. It carries upstream's dependency and installer fixes, with every enhancement of custom-v1.6.0.13 unchanged.

## From upstream v1.6.1

- **Security advisories fixed:** `serde_json` 1.0.157 (custom.13 ships 1.0.154) fixes RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659, one of them a stack overflow when parsing untrusted input.
- **`rusqlite` 0.44**, with SQLite 3.55.0. Upstream needed no source change for it, and neither did the fork.
- **`install.sh` in containers:** where systemd lacks CAP_SYS_ADMIN (unprivileged LXC, rootless Podman), the official unit leaves out its three seccomp directives instead of failing to start (217/USER). `install-hub.sh` got the same fix.
- The Rust toolchain is pinned (1.100.1), and unused dependencies fail the build.
- Every other dependency change is upstream's own; the fork adds none.

## Unchanged

- Same schema (15) as v1.6.0, v1.6.1 and every custom release. No migration runs.
- Every enhancement and setting of custom.13 works as before: 总览 and renewals, assets and recovery, resource and network analysis, inspections, exposure monitoring, agent editions, and 外部接入 with its credentials, limits and deployment neutrality.
- No new privilege or setting. OAuth is still not supported.

## Agents in this release

- **Bundled Windows agent:** [`custom-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.1.1) (upstream agent v1.3.1), SHA-256 as pinned in `windows-agent.pin`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.1.1), signed offline with key `c826f2eb00a37af9`. Its installer follows upstream's container fix (see its notes).
- **Official Linux agent:** relayed from upstream as before; now v1.3.1.
- Agents of the previous releases (1.3.0.2) keep working. Update them from the 更新 page when convenient; the hub never updates a node by itself.

## Upgrade and rollback

- **Upgrade:** a drop-in image change from custom.13 (or from official v1.6.1 or v1.6.0); see `custom/DEPLOYMENT.md`. Back up first, as always.
- **Roll back to custom.13:** change the image in place. custom.13 opens the volume this release has written, and restores its panel backups. AI credentials keep working across the upgrade and the rollback; a restore voids them, as every restore does.
- **Roll back to an official image:** possible as before, without the enhanced features and with automatic expiry extension back.

## Known limitations

- **`chrono` is unmaintained** (RUSTSEC-2026-0543, informational, not a vulnerability). It is an upstream dependency at 0.4.46, the version upstream v1.6.1 uses, and it is left unchanged here; the dependency audit reports it as an allowed warning. A replacement belongs upstream.
- Earlier releases (custom.13 and before, agents 1.3.0.2) still ship `serde_json` 1.0.154 until they are replaced.

## Tested

- **custom-ci:** Rust and panel checks with Rust 1.100.1 and upstream's unused-dependency rule (353 Rust tests); the lifecycle against the agent candidate (official ⇄ Linux 增强版 with the new `install.sh`); the one-command matrix with the published signed releases on nine platforms.
- **custom-build:** amd64 and arm64 images, then:
  - the container test from the official 1.6.1 image and back, with the latest official agent relayed after its signature check;
  - **custom.13 to this release and back** on one volume (`scripts/custom-release-upgrade-test.sh`), with a node, settings, an asset record, a recovery project and payment, finance and analysis settings and an AI credential: the data unchanged across the upgrade, a restart and the rollback; credentials served both ways; custom.13 restoring this release's panel backup (credentials voided, as for any restore); the pre-upgrade volume backup in both directions.
- **custom-ai-isolation:** every deployment scenario of custom.13, unchanged.
- **custom-windows-e2e:** the bundled Windows agent, and the Windows agent 1.3.1.1 candidate built by the agent's CI, against this hub.
- **audit:** no advisory in this release's dependencies.
