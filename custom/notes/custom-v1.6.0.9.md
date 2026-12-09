Draft, not yet released: waits for custom Linux 1.3.0.2 to be signed and published, and for the owner's approval.

Ninth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It simplifies installing, switching and updating agents.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–8. No migration runs.
- The public status page, themes and public node list are not modified.
- The official Linux agent, `/agent/{arch}`, its signature check and `install.sh` are unchanged.

## New in this release

- **Install dialog: Linux, Linux 增强版, Windows.** The tab opens on the edition the node's agent reports (from its hello, never its version number); a new node opens on the tab last chosen for one in this browser. The tab decides what the command installs:
  - **Linux:** the official agent; on a Linux 增强版 machine it switches back to the official agent (same node; collection stops, history and baseline kept, nothing read as closed).
  - **Linux 增强版:** a line for your own Linux 增强版引导脚本 (bootstrap): it installs Linux 增强版, replaces the official agent (same node, collection on), or updates or reinstalls it (collection kept). The line is data, never executed; the bootstrap and every signature check are yours.
  - **Windows:** a fresh install has exposure collection on; a reinstall or update keeps the machine's setting; a current agent is left alone (no restart).
- **Update page: the same three tabs**, each with its own release: the official agent's upstream release; Linux 增强版's latest GitHub release and the version this hub relays, as two sources; the Windows agent this hub bundles, and the latest published one. Node counts per edition: up to date, to update, newer, unknown, offline. One command per edition; none switches editions: the official command refuses a Linux 增强版 machine, the 增强版 command runs only the installer already verified on the machine.
- **Exposure history** records an agent switched to an edition without collection, and back.

## Agents in this release

- **Bundled Windows agent:** `custom-v1.3.0.2` (1.3.0.2), unchanged.
- **Relayed Linux 增强版:** `custom-linux-v1.3.0.2` (to be pinned after it is signed and published).

## Upgrade and rollback

A drop-in image change; see `custom/DEPLOYMENT.md`. Nothing changes on any node because of the hub upgrade.
