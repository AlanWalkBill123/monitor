Ninth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It simplifies installing, switching and updating agents.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–8. No migration runs.
- The public status page, themes and public node list are not modified.
- The official Linux agent, `/agent/{arch}`, its signature check and `install.sh` are unchanged.
- Nothing changes on any node because the hub is upgraded.

## New in this release

- **Install dialog: Linux, Linux 增强版, Windows.** The tab opens on the edition the node's agent reports (from its hello, never its version number); a new node opens on the tab last chosen for one in this browser. The tab decides what the command installs:
  - **Linux:** the official agent; on a Linux 增强版 machine it switches back to the official agent (same node; collection stops; history and baseline kept; nothing read as closed).
  - **Linux 增强版:** a line for your own **Linux 增强版引导脚本** (bootstrap), never a command to trust: it installs Linux 增强版, replaces the official agent (same node, collection on), or updates or reinstalls it (collection kept). The line is data and is never executed; the bootstrap and every signature check are yours.
  - **Windows:** a fresh install has exposure collection on; a reinstall or update keeps the machine's setting; a current agent is left alone (no restart).
- **Update page: the same three tabs**, each against its own release: the official agent's upstream release; Linux 增强版's latest GitHub release and the version this hub relays, as two sources; the Windows agent this hub bundles, and the latest published one. Counts per edition: up to date, to update, newer, unknown, offline; an unknown version is never shown as up to date. One command per edition, none of which switches editions: the official command refuses a Linux 增强版 machine; the 增强版 command runs only the installer already verified on the machine.
- **Exposure history** records an agent switched to an edition without collection, and back. Exposure notifications stay as configured (off by default).

## Agents in this release

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2) (1.3.0.2), unchanged from custom.8, SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2), built by custom-linux-build run 48474605676 from agent commit `cf4653adb2650b5f30a0d913eda6b31bdd7c1d5d`, signed offline with key `c826f2eb00a37af9`. Pinned by its manifests' SHA-256: x86_64 `efa3f8aca25c26ffdacf708afc9c14d5719ddc134d9784ce83cd659adc3b07e7`, aarch64 `64a5ee03f021cc5e84b8676e2f332dfab1e2e3174edda9f85aab48c83bdcdfe5`.
- **The bootstrap** for Linux 增强版 is `scripts/custom-linux/bootstrap.sh` at that agent commit, SHA-256 `55e5e4abd9411b1c4c0a6f52e0f660497abda25c73720ca584f58f0eb9d67a04`. Save it yourself after comparing its two fingerprints with your own key record; the hub never provides it.
- Nodes installed with custom Linux 1.3.0.1 update once through the 「Linux 增强版」 installation line; from then on the update page's command works.
- Nodes on the official Linux agent are unaffected and need nothing.

## Upgrade and rollback

A drop-in image change; see `custom/DEPLOYMENT.md`. Rolling back to custom.8 needs no restore: nodes are unaffected.
