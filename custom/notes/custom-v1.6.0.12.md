Twelfth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds **外部接入**: read-only access to monitoring data for AI assistants and scripts, through REST, OpenAPI and remote MCP. It is served on a second, optional listener that is **off by default** and reachable only over NetBird in this release.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–11. No migration runs.
- The public status page, the official Linux agent, `/agent/{arch}`, its signature check and `install.sh` are unchanged.
- Nothing changes on any node because the hub is upgraded.

## New in this release: 外部接入 (`/admin/integrations`)

- **Off unless you turn it on, twice.** Without `--ai-listen` no AI port exists. With it, the integration stays switched off (every request `503`) until 外部接入 → 启用. 紧急停用 stops it at once.
- **A separate, minimal listener** (`--ai-listen 0.0.0.0:28082`) serving only:
  - REST under `/api/ai/v1/` (GET only);
  - its OpenAPI 3.1 document at `/openapi.json`;
  - remote MCP at `/mcp`, built on the official `rmcp` SDK: stateless, protocol 2026-07-28 and the older `initialize` versions, 9 read-only tools.

  Nothing of the panel, admin, sign-in, agent, install, backup or settings routes is reachable there.
- **Credentials per assistant** (`mai_…`, shown once, stored only as a hash). Each one sets:
  - REST and/or MCP;
  - which nodes: all including future ones, a list, or groups — this must be chosen;
  - which data, by scope. Costs and renewal dates, real IP addresses, and private notes are separate scopes, **off by default**;
  - an expiry of 1–90 days;
  - a rate.

  Revoking takes effect on the next request. Rotation can keep the old secret for an hour or a day.
- **The data follows the panel.** The same functions compute the same figures. Nodes outside a credential's grant are excluded before anything is counted. Missing data is `null` with a reason, never 0 or "healthy". Local listening sockets are labelled as local observations, not confirmed public exposure.
- **Inspection data:** open alerts, recent events and a live summary for the credential's nodes. Stored report text is never served. The report list appears only for credentials covering every node, and each section's counts only under that section's scope.
- **The hub's own peer check**, `--ai-allow-peer`, uses the TCP peer address and never a header. It is **mandatory** with a wildcard address: without it the AI listener does not start, and monitoring continues.
- **Access log** without tokens, headers or free text. Floods of refused requests are folded into one line per minute.
- **Security notices** through the existing channels:
  - a revoked, expired or voided credential still in use;
  - the integration switched on or off, or every credential voided.

  Each event is notified at most once every 6 hours, with repeats counted, and at most 6 notices go out per hour in total.
- **Every restore voids every AI credential**, whether from the panel or from a volume. That holds even for a backup this same installation made before a revocation. Re-enabling does not revive them; reissue each one. The state file `monitor-ai.state` beside the database is new; see Backup and restore below.
- **The panel's backup file** now carries only voided AI credentials. The rest of the backup is unchanged.

The full contract, limits and operations are in `custom/AI.md`.

## Turning it on in production

AI access is not enabled by the upgrade. When you want it, follow `custom/AI.md`, "生产环境部署", in order:

1. Record the host's Docker firewall backend and current publications (read-only).
2. Install the host firewall rule (`custom/ai-firewall/`, loaded before Docker at boot and re-checked every 5 minutes). Continue only when `monitor-ai-firewall.sh verify` prints OK.
3. Restrict the NetBird peers allowed to reach port 28082, both in NetBird's access control and in `--ai-allow-peer`.
4. Add the documented Compose lines: `--ai-listen 0.0.0.0:28082`, `--ai-allow-peer <peer>/32`, and the publication `"0.0.0.0:28082:28082"`.
5. From outside NetBird, port 28082 must give no answer on IPv4 or IPv6; from an allowed peer, `503`.
6. Issue credentials, then 启用.

The rollback for each step is in the same section.

## Backup and restore

- Volume backups now exclude `monitor-ai.state`, and volume restores delete it (`custom/DEPLOYMENT.md`). Panel backups need nothing new.
- **A whole-machine or disk snapshot rollback cannot be detected.** It brings back the credentials and the switch as they were. Right after such a rollback:
  1. click 外部接入 → **全部作废**, or start once with `--ai-invalidate-all`;
  2. reissue the credentials;
  3. then re-enable.

## Measured

Musl release builds, loopback fixtures; the AI limits at their maximum (ten times the default), ten clients.

- **Binary:** amd64 11,436,688 B (+1.65 MiB, of which the MCP SDK is about +1.10 MiB); arm64 9,801,648 B (+1.26 MiB).
- **Idle memory:** 8.1 → 9.8 MiB (6 nodes); 16.0 → 17.7 MiB (500 nodes). Peak under load: 29 MiB at 500 nodes.
- **Within the limits:**
  - 6 nodes: no measurable effect on inspection or the main listener's median.
  - 500 nodes: the daily inspection report takes 1.49 s against 1.37 s on custom.11, and the main listener's p99 rises from 16 to 26 ms.
- **Clients that ignore 429** (about 2,000 refused requests a second) slowed the 500-node inspection build 3.4× and raised the main listener's p99 to 53 ms. Refusals cost CPU even when nothing is served.

## Known limitations and remaining risks

- **Private only.** Assistants that run in their vendors' clouds cannot connect yet. That covers Grok Bot, the xAI API, ChatGPT, dots, Muse and the Grok app. The public route (static tokens) and OAuth are the next release. The per-credential "reach" that the public route will use is already enforced, but cannot be set.
- **Same process.** The AI listener shares the hub's process. It has its own router, limits and gates, but it is not a sandbox. The release build aborts on panic: a panic in AI code, or in the MCP SDK's request parsing, would stop monitoring too. There is no `unwrap` in the AI code, and 1,500 random inputs gave no failure. This is reviewed again (gate G-P) before any public exposure.
- **Request floods** cost CPU even when refused (above). A public route will need limits in front of the hub.
- **Snapshot rollbacks** revive old credentials until 全部作废 (above).
- **Restores on a filesystem without file birth times** are detected by the database file's inode, which can be reused. The documented restore deletes the state file, which is the reliable path.
- **Not tested here:** real NetBird (simulated with an interface named `wt0`), the Codex and Grok command-line clients, the MCP Inspector, and loads longer than a minute.

## Tested

- **custom-ci** on the released commit: Rust and panel checks, including the AI suite. The AI suite covers:
  - listener separation: every main-router path on the AI port;
  - authentication, revocation, rotation, the switch;
  - node and scope isolation, with a scan for secrets;
  - report metadata permissions;
  - missing data;
  - MCP 2025-06-18, 2025-11-25 and 2026-07-28;
  - limits and lockout;
  - every restore path;
  - 1,500 seeded random inputs.
- **custom-build:** binaries and images for amd64 and arm64, and the container acceptance test.
- **custom-ai-isolation**, on disposable runners and a KVM guest:
  - Docker's iptables and nftables backends, both rule modes;
  - IPv4 and IPv6, with spoofed forwarding headers;
  - the real TCP peer through Docker's NAT, and the fail-closed result through docker-proxy;
  - container and Docker restarts;
  - NetBird down, including the hub started without it;
  - a flushed rule detected and restored;
  - the listener refusing a wildcard without `--ai-allow-peer`;
  - real reboots with the rule loaded before Docker;
  - every documented restore path in the deployment shape.
- **custom-windows-e2e:** the bundled Windows agent against the hub.
- **Interoperability, local:**
  - the official MCP Python SDK (2026-07-28 and 2025-11-25): all 9 tools;
  - Claude Code: all 9 tools.

## Agents in this release (unchanged from custom.9–11)

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2), SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`.
- **Relayed Linux 增强版:** [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2), signed offline with key `c826f2eb00a37af9`.
- No agent release was made for this change.

## Upgrade and rollback

- **Upgrade:** a drop-in image change; see `custom/DEPLOYMENT.md`.
- **Roll back to custom.11:** remove any `--ai-*` options and the 28082 port line first, because custom.11 refuses unknown options. Then change the image in place. Nodes are unaffected.
