# 外部接入 (Monitor AI Connect) — custom.12

Read-only access to monitoring data for AI assistants and scripts: REST under
`/api/ai/v1/`, its OpenAPI document, and remote MCP at `/mcp`. These are served
by a second, optional listener with its own minimal router.

custom.12 is the **private** foundation: static credentials, reachable over
NetBird only. The public route (Grok Bot, the xAI API) and OAuth (ChatGPT, dots,
Muse, the Grok app) are custom.13. Design and decisions:
`reviews/phase12/DESIGN.md` (owner's review folder, outside this repository).

## What is and is not exposed

- **Off by default.** Without `--ai-listen` no port exists. With it, the
  panel switch (外部接入 → 启用 / 紧急停用) is the global stop: when it is off,
  every request gets `503`.
- **Separate router** (`src/ai/mod.rs`). Nothing from the main router is
  mounted: no panel, no admin, sign-in, agent, install, backup, restore,
  settings or theme route. Any other path gets `404` before authentication.
  A test sends every main-router path, with every method, with and without
  a token and a session cookie, and requires `404` or `405`.
- **Read-only.** REST answers `GET` only. The MCP tools are annotated
  `readOnlyHint`, and the query layer has no write path. The only writes are
  the access log and counters.
- **Never returned:** agent tokens, the password hash, sessions, the
  registration key, GitHub settings, notification URLs or secrets, signing
  keys, environment, files, backups, or stored inspection report text. The
  replies are built field by field from allow-lists (`src/ai/query.rs`). No
  stored structure is serialized whole. A test scans every reply for the
  fixture's secrets.

## Data contract

| Rule | How |
|---|---|
| Grant first | Every query function takes the `Grant`. Nodes are intersected with it **before** any count, sum or list. A node outside the grant gets the same `404` as a missing one. |
| Scopes | `monitor.status`, `.resource`, `.network`, `.exposure`, `.services`, `.assets`, `.inspection`, and **opt-in** `.finance`, `.addresses`, `.notes`. A field whose scope is missing reads `"withheld: scope … not granted"`. |
| Missing is missing | Unknown figures are `null`, with a state: `never_reported`, `offline`, `insufficient`, `partial`, `not_collected`, `stale`, `unsupported`. They are never shown as 0 or "ok". |
| Exposure | `reachability: "not_assessed"`. Listeners are local observations, never "confirmed public exposure". Listeners are listed only for a fresh, accepted collection. |
| Inspection | Open alerts and events for granted nodes, kept only when the kind's scope is granted too (resource or network). A live summary computed over the granted nodes. The report index (id, kind, times, delivery status) only for grants covering every node. Each section's counts appear only under that section's scope (finance, obligations and actions need `monitor.finance`). Never a report's text, title, channels or delivery errors. |
| Units | Resource `coverage` is a fraction (0–1). Network coverage fields are `*_pct`. Percentiles state what they are of (`minute_means` / `hourly_means`). |
| Free text | Names, groups, notes and service text have control characters and bidirectional overrides stripped and are capped. Each reply lists them in `meta.untrusted_text_fields`. |
| Same numbers as the panel | The query layer calls `analysis`, `network`, `verdict`, `exposure` and `inspect`. It does not re-implement them. Probe series are read without the admin page's reconciliation write. |

The REST endpoints and their scopes are in `src/ai/openapi.json` (OpenAPI 3.1,
hand-written). A test keeps its paths equal to the router's. The nine MCP
tools are `get_overview`, `list_nodes`, `get_node_detail`,
`get_resource_analysis`, `get_network_analysis`, `get_exposure`,
`list_services`, `get_asset_summary` and `get_inspection_summary`.
`tools/list` shows only the tools whose scope is granted, and `tools/call`
checks the scope again.

## Credentials

- `mai_` followed by 43 base64url characters (256 bits from the OS). Shown
  **once**. The hub keeps only its SHA-256.
- Accepted only as `Authorization: Bearer`. A query parameter named `token`,
  `access_token`, `key`, `api_key`, `apikey` or `bearer` is refused with
  `400`. Cookies, `X-API-Key` and forwarding headers never authenticate.
- Each credential carries:
  - its protocols (REST, MCP);
  - nodes: all including future nodes, a list, or groups. This must be
    chosen; groups are resolved on every request;
  - scopes;
  - rate (requests per minute);
  - expiry (1–90 days);
  - reach.
- Revocation is write-through and applies to the next request. Rotation can
  keep the old secret for 0 s, 1 h or 24 h. A revoked, expired or voided
  credential cannot be edited back to life; issue a new one.
- **Reach.** `private` means any admitted peer that is not a public proxy.
  `public` (custom.13a) means through the public route's proxy, recognised by
  its TCP address (`public_peers`). Reach is enforced now, independently of
  OAuth, so Grok Bot's static-token route will not depend on the ChatGPT
  work. This release refuses to set `public_peers` or the `public` reach.

## Limits

| | Default | Range |
|---|---|---|
| Per credential | 60/min, burst ⅓ of that (at least 20) | 1–600 |
| History queries (resource, network, export) per credential | 10/min | 1–60 |
| All credentials | 300/min | 1–3000 |
| History queries in flight | 1 (own gate; waits up to 5 s) | — |
| Requests in flight | 8 | — |
| Request body | 64 KiB | — |
| Reply | 256 KiB (export 2 MiB); larger asks for `node_id`, a shorter range or a cursor | — |
| Timeout | 15 s | — |
| Unknown tokens per address | 20 in 10 min, then further unknown tokens from that address get `429` for 15 min | — |

History queries also answer `503` with `Retry-After` while a scheduled
inspection job runs, so inspection never waits behind AI.

**Lockouts never block a valid credential.** A request from a locked-out
address is still checked, and a valid token is served. Only unknown tokens are
refused. Revoked or expired credentials are not counted at all: they are
identified credentials, not guesses. A stale client on a shared address
(NAT, or the public proxy in 13a) can therefore not lock other assistants out.

## Access log and security notices

- The log keeps, per request: time, credential, protocol, route or tool, the
  enumerated arguments only (`range=7d node=3`), the number of nodes returned,
  the status and reason, bytes, duration, and the **TCP peer** address as the
  AI listener saw it.
- It never records tokens, headers or free text. Unknown tokens and lockouts
  are folded into one line per address and minute.
- It is flushed once a minute, in one transaction, to `ai:audit:YYYYMMDD`
  (at most 2,000 events a day; the overflow is counted) and kept for 30 days
  (1–90).
- Security notices go through the configured notification channels:
  - a revoked, expired, voided or rotated-out credential in use (on);
  - the integration switched on or off, and every credential voided (on);
  - an address locked out (off).
- **Notices are deduplicated and rate-limited.**
  - One notice per event and credential (or address) per 6 hours; repeats are
    counted and reported in the next notice.
  - At most 6 notices per rolling hour across all kinds; anything held back
    is counted in the next notice that goes out.
  - A flood of revoked-token requests sends one notice per 6 hours, never one
    per request.

## Backup and restore (备份与恢复)

**Every supported restore voids every AI credential**, revoked or not, even
from a backup made by this same installation. Re-enabling the integration
does not revive them; each credential must be reissued.

| Restore path | What voids the credentials |
|---|---|
| Panel 数据 → 恢复 | The restore itself voids them, whatever the file holds. |
| A panel backup file restored any other way (copied over the database) | The panel's backup copy already carries only voided credentials. |
| Volume restore, current procedure (`DEPLOYMENT.md`) | The state file is excluded from the tar and deleted on restore, so at startup "state file missing" voids them. |
| A volume tar from the older procedure (state file inside), restored the old way | The restored database is a new file. The state file records the database file's birth time (and inode), which a newly extracted file cannot carry over, so they are voided. The inode alone is not enough: CI saw a filesystem give the new file the deleted one's inode number. |
| A database file copied back by hand | Its epoch is behind the state file's (the epoch rises with every credential change), so they are voided. A copy taken after the last change, with the state file left untouched, is not detectable: use 全部作废. |
| **Whole-disk or VM snapshot rollback** | **Not detectable**: the database and the state file roll back together. Use 全部作废 (外部接入) or start once with `--ai-invalidate-all`. |

How the detection works:

- The state file is `monitor-ai.state` beside the database (mode 0600,
  written atomically). It holds a random generation, an epoch, and the
  database file's identity (birth time from `statx`, and inode); the
  `ai_state` row holds the same generation and epoch. On a filesystem that
  keeps no birth time only the inode is compared, which a reused inode
  number can defeat: there, delete the state file on restore as the
  procedure says, or use 全部作废.
- Every credential records the generation it was issued under, and is
  accepted only under the current one.
- The file is not created until the first credential is issued, so a hub
  that never uses the integration writes nothing new.
- If the file cannot be read or written, every credential is refused and
  外部接入 says why. Monitoring continues.

## Deployment: NetBird and Docker (Docker 与防火墙)

**Flags:**

```
--ai-listen 0.0.0.0:28082        # absent: no AI listener (default)
--ai-allow-peer 100.64.0.0/10    # repeatable; TCP peers admitted, others closed before any answer
--ai-invalidate-all              # voids every AI credential at startup
```

- A failed AI bind is logged, shown on 外部接入 (监听失败), and retried every
  minute. The main listener and monitoring are never affected.
- The hub logs a warning when the AI address is a wildcard without
  `--ai-allow-peer`.

**Docker:** see `custom/ai-firewall/docker-compose.ai.example.yml`.

- **Publish explicitly on `0.0.0.0:28082`.** That is IPv4 only, so Docker
  creates no IPv6 publication.
- **Docker's nftables backend** (`"firewall-backend": "nftables"`) does not
  enable forwarding itself: the host must set `net.ipv4.ip_forward=1` and,
  with IPv6 on, `net.ipv6.conf.all.forwarding=1`, or Docker does not start.
  The rule below works the same on both backends.
- **Do not publish on the NetBird address.** With NetBird down at boot,
  Docker cannot bind it and the whole container, monitoring included, would
  not start.
- Docker's DNAT bypasses UFW and `INPUT`, so a firewall rule must act on the
  forward path. `custom/ai-firewall/monitor-ai-firewall.sh` drops every new
  connection whose *original* destination port is 28082 unless it arrived on
  `wt0`.
  - **nft mode** (preferred, any Docker backend) uses its own `inet monitor_ai`
    table. The systemd unit `monitor-ai-firewall.service` loads it **before**
    `docker.service`, so no boot window exists.
  - **docker-user mode** (iptables backends without `nft`) adds a
    `DOCKER-USER` rule for IPv4 and IPv6.
- `--ai-allow-peer` checks the **TCP peer** address inside the container.
  - With Docker's DNAT this is the real client: the NetBird peer.
  - Through `docker-proxy` (for example a connection to the host's loopback)
    the peer is the bridge gateway. That address is not in the NetBird range,
    so the connection is closed (fail-closed). Do **not** add Docker's bridge
    range to the allow-list.

**Applying it on a host (the owner, after reviewing):**

1. Run `monitor-ai-firewall.sh status` and record the backend and the current
   `28081` publication.
2. Install the script to `/usr/local/sbin/` and the unit to
   `/etc/systemd/system/`, then run
   `systemctl enable --now monitor-ai-firewall`.
3. Add the compose lines.
4. From a NetBird peer, `curl -H "Authorization: Bearer …" http://<hub-netbird-ip>:28082/api/ai/v1/`
   should answer `200`.
5. From outside, IPv4 and IPv6 to the public address on port 28082 should get
   **no answer**.

`scripts/custom-ai-isolation-test.sh` and the `custom-ai-isolation` workflow
run these checks on disposable hosts:

- IPv4 and IPv6, with spoofed `X-Forwarded-For` and `X-Real-IP`;
- `docker restart` and `systemctl restart docker`;
- NetBird down, including the hub started without it;
- real reboots in a KVM guest;
- both Docker firewall backends, and both modes.

## Rollback to custom.11

1. Remove `--ai-listen`, `--ai-allow-peer` and `--ai-invalidate-all` (and
   the 28082 port line) first. Older hubs refuse unknown options.
2. The `ai*` setting rows stay inert.
3. Optionally, 外部接入 → 设置 → 删除全部接入数据 removes them.

## Isolation limits (gate G-P before custom.13)

- The AI listener shares the hub's process. It has its own router, limits
  and gates, but it is not a sandbox.
- The release build uses `panic = "abort"`, so a panic in AI code would stop
  the hub. There is no `unwrap` or `expect` in `src/ai/`, and every input is
  parsed into closed types or bounded numbers.
- The `panic=abort` risk is reviewed again with custom.12's evidence before
  any public exposure.

## Dependencies

`rmcp` 3.13 (the official MCP SDK), with `default-features = false` and only
the features `server` and `transport-streamable-http-server`.

- It is stateless: no session store, no SSE keep-alive, JSON replies.
- It adds no HTTP client, no OAuth, and no second major version of `reqwest`,
  `rand` or `hyper`.
- Origin validation stays on with an empty allow-list, as a second layer.
