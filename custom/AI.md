# 外部接入 (Monitor AI Connect) — custom.13

Read-only access to monitoring data for AI assistants and scripts: REST under
`/api/ai/v1/`, its OpenAPI document, and remote MCP at `/mcp`. These are served
by a second, optional listener with its own minimal router.

custom.13 makes the listener **network-neutral**: it binds whatever address
the administrator names and assumes no VPN, firewall, proxy or interface.
Static credentials work wherever the operator deploys it, including through an
HTTPS reverse proxy for assistants in a vendor's cloud (Grok Bot, the xAI
API). OAuth (ChatGPT, dots, Muse, the Grok app) is deferred until there is an
actual requirement; nothing of it is implemented. Design and
decisions: `reviews/phase12/DESIGN.md`, `DECOUPLING.md` and `reviews/custom13/`
(owner's review folders, outside this repository).

## Who is responsible for what

| The hub (this code) | The operator (the deployment) |
|---|---|
| The listening address and port (`--ai-listen`) | Whether that port is reachable from a private or a public network |
| Authentication of every request, credential expiry and revocation | Host or provider firewalls |
| Read-only permissions: protocols, nodes, data scopes | VPNs and overlay networks |
| Redaction of fields outside a credential's scopes | Reverse proxies and TLS termination (HTTPS) |
| Rate, size, connection and time limits | Additional IP restrictions |
| The access log and security notices | Additional proxy authentication or custom headers |
| Host/Origin checks and MCP protocol security | |
| An optional peer restriction (`--ai-allow-peer`) as defence in depth | |

The hub never configures a firewall, never requires one, and never reads a
forwarded header (`X-Forwarded-For`, `Forwarded`, `X-Real-IP`). Behind a
reverse proxy the TCP peer it sees, logs and rate-limits by is the proxy.

## What is and is not exposed

- **Off by default.** Without `--ai-listen` no port exists. With it, the
  panel switch (外部接入 → 启用 / 紧急停用) is the global stop: when it is off,
  every request gets `503`.
- **Every route needs a credential**, `/openapi.json` included. There is no
  anonymous access to any data.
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
- Accepted only in the `Authorization` header. **`Authorization: Bearer
  mai_…` is the documented form**; configure every client with it where the
  client allows. For clients that send the value without a scheme (xAI's
  remote MCP `authorization` field, below), a bare value is also taken, but
  only if it is exactly a Monitor token (`mai_` and 43 base64url characters);
  anything else without a scheme is treated as no credential. A bare token
  then goes through exactly the same checks as a `Bearer` one (lookup,
  expiry, revocation, the custom.12 boundary, protocol, nodes, scopes,
  rates, the unknown-token lockout, the access log). A query
  parameter named `token`, `access_token`, `key`, `api_key`, `apikey` or
  `bearer` is refused with `400`. Cookies, `X-API-Key` and forwarding headers
  never authenticate.
- Each credential carries:
  - its protocols (REST, MCP);
  - nodes: all including future nodes, a list, or groups. This must be
    chosen; groups are resolved on every request;
  - scopes;
  - rate (requests per minute);
  - expiry (1–90 days).

  Nothing in a credential depends on where the request comes from. A
  network source restriction, if wanted, is separate: `--ai-allow-peer` on
  the listener, or the operator's firewall or proxy.
- Revocation is write-through and applies to the next request. Rotation can
  keep the old secret for 0 s, 1 h or 24 h. A revoked, expired or voided
  credential cannot be edited back to life; issue a new one.
- **Credentials from before custom.13** keep custom.12's network boundary
  until an administrator confirms them; see "从 custom.12 升级".

## Limits

| | Default | Range |
|---|---|---|
| Per credential | 60/min, burst ⅓ of that (at least 20); charged before the global one, so a client past its own rate spends nothing of the others' allowance | 1–600 |
| History queries (resource, network, export) per credential | 10/min | 1–60 |
| All credentials | 300/min | 1–3000 |
| History queries in flight | 1 (own gate; waits up to 5 s) | — |
| Requests in flight | 8 | — |
| Request body | 64 KiB | — |
| Reply | 256 KiB (export 2 MiB); larger asks for `node_id`, a shorter range or a cursor | — |
| Timeout | 15 s | — |
| Unknown tokens per address | 20 in 10 min, then further unknown tokens from that address get `429` for 15 min | — |

Before a request is read (`src/ai/serve.rs`, the AI listener only; the main
listener is unchanged):

| | Limit |
|---|---|
| Connections open at once | 256 in all, 32 from one address (IPv6: one /64); past either a new connection is closed at accept, counted on 外部接入 |
| Request head | 10 s to arrive, first or next on a kept-alive connection; 16 KiB and 64 fields (`431` past either) |
| Request body | 64 KiB, read only after authentication and within the 15 s timeout (`413` past it, `400` if the client stops sending) |
| Response to a client that stops reading | the connection is aborted after 60 s (TCP_USER_TIMEOUT) |
| One connection | 300 s in total, then closed between requests |
| Protocol | HTTP/1.1 only (the hub has no HTTP/2; a reverse proxy may speak HTTP/2 to clients) |
| CPU | the AI listener runs on its own runtime: 2 worker threads at a lower priority (nice +10), so under contention monitoring's threads go first |

History queries also answer `503` with `Retry-After` while a scheduled
inspection job runs, so inspection never waits behind AI.

**Lockouts never block a valid credential.** A request from a locked-out
address is still checked, and a valid token is served. Only unknown tokens are
refused. Revoked or expired credentials are not counted at all: they are
identified credentials, not guesses. A stale client on a shared address (NAT,
or every client behind one reverse proxy) can therefore not lock other
assistants out.

## Access log and security notices

- The log keeps, per request: time, credential, protocol, route or tool, the
  enumerated arguments only (`range=7d node=3`), the number of nodes returned,
  the status and reason, bytes, duration, and the **TCP peer** address as the
  AI listener saw it. Behind a reverse proxy that is the proxy's address,
  not the client's: the proxy's own log has the client.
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
| **Whole-disk or VM snapshot rollback** | **Not detectable** by the hub: the database and the state file roll back together. Follow the procedure below. |

### After a whole-machine (VM or disk snapshot) rollback

A snapshot brings back everything as it was when it was taken, including:
- every credential that was valid then, even if it has been revoked since;
- the switch, so if the integration was enabled at that moment it is enabled
  again at boot.

The hub cannot tell this from a normal restart. Until you act, those
credentials work again from wherever the AI port is reachable. Required
procedure, as soon as the restored machine is up:

1. Open 外部接入 and click **全部作废**. This voids every credential and
   switches the integration off in one step.
   - Without the panel, add `--ai-invalidate-all` to the compose `command:`
     and run `docker compose up -d monitor`.
   - Remove the flag again afterwards: it voids everything on every start.
2. On each assistant, replace the token with a newly issued one (外部接入 →
   新建凭据). Delete the void ones.
3. Re-enable with 启用 only after step 2.
4. Check 访问日志 for any use between the boot and step 1. Requests made with
   a voided credential are recorded with their source address.

The same procedure applies to any restore the table above marks as not
detectable: a hand copy of a database taken after the last credential
change, or a restore on a filesystem without birth times that kept the state
file.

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

## 部署方式 (deployment)

The hub needs only `--ai-listen ADDRESS:PORT`. Everything else in this
section is a choice of the operator; the examples under `custom/examples/`
are optional and never installed or run by the hub.

### Common to every scenario

1. **Upgrade first, without AI.** Change only the image (a drop-in, see
   `custom/DEPLOYMENT.md`) and check monitoring as usual. Without
   `--ai-listen` nothing about AI exists.
2. **Choose a scenario below** and make the network part ready first, so the
   port is never reachable in a way you did not intend.
3. **Add the listener**: `--ai-listen` (any address: `0.0.0.0`, `[::]`, a
   specific address, `127.0.0.1`), optionally `--ai-allow-peer`, and a port
   publication if the scenario needs one. The integration is still
   **switched off**: every AI request gets `503`.
   ```sh
   docker compose logs --tail=20 monitor | grep 'AI listener'
   # AI listener on 0.0.0.0:28082; source restriction: none (any network ...)
   ```
   外部接入 shows the same: 监听地址, 来源限制, 连接地址, 允许的主机名.
4. **Set 连接地址** (the URL you will give assistants) and, if it is a host
   name, list the name under **允许的主机名**. IP addresses are always
   accepted; any other name gets `403` (DNS-rebinding protection). The panel
   warns when the URL's name is not listed.
5. **Verify from where it should and should not be reachable** (each
   scenario lists what to expect), then issue credentials and 启用.
6. **Rollback** at any step: 紧急停用 (immediate), then remove the `--ai-*`
   entries and the port line and `docker compose up -d monitor`.

Port publication with Docker: `"0.0.0.0:28082:28082"` publishes on IPv4 only;
an unqualified `"28082:28082"` also publishes on IPv6. Docker publishes by
DNAT in its own chains, before the host's INPUT chain or UFW see the packet,
so **a host firewall's INPUT rules do not close a published port**: use the
provider's firewall, `DOCKER-USER`/a forward-hook rule (scenario 4), or don't
publish (scenarios 3 and 5).

What the hub sees as the peer (for `--ai-allow-peer` and the access log):

| Path | TCP peer the hub sees |
|---|---|
| Direct, Docker port published with DNAT (the usual iptables or nftables backend) | the real client |
| Through Docker's userland proxy (`docker-proxy`: from the host itself, or IPv6 to an IPv4-only container) | the Docker bridge gateway, the same for every client |
| Through a reverse proxy | the proxy |
| `network_mode: host` | the real client |

So `--ai-allow-peer` can tell clients apart only on paths where the peer is
the client. Never add a Docker bridge range to it to "make it work": that
admits everything that came through the userland proxy.

### 1. Direct access behind a provider firewall

The provider (VPS or cloud) firewall decides which source addresses reach the
port. The hub needs nothing else.

```yaml
services:
  monitor:
    command: [..., --ai-listen, 0.0.0.0:28082]
    ports:
      - "0.0.0.0:28082:28082"
```

- In the provider's firewall, allow TCP 28082 only from the clients' public
  addresses. Optionally repeat them in `--ai-allow-peer` as a second layer.
- Plain HTTP: the token crosses the network in the clear. Use this only
  where that is acceptable (a trusted path between fixed addresses);
  otherwise use scenario 3.
- Verify from an allowed client: `503` before 启用, then `401` without and
  `200` with the token. From a non-allowed address: no answer (timeout).

### 2. A private VPN or overlay network

Any VPN or overlay (WireGuard, Tailscale, NetBird, ZeroTier, …). Either:

- listen on the overlay address itself (`--ai-listen 10.8.0.1:28082`), with
  the hub on the host network or the port published on that address. If the
  overlay is not up when the hub starts, binding fails; the hub retries every
  minute and monitoring is unaffected. With Docker, publishing on an address
  that does not exist yet makes the whole container fail to start: prefer
  the wildcard below in that case; or
- listen on the wildcard, publish `0.0.0.0:28082`, and keep the port closed
  outside the overlay with the provider firewall or scenario 4. Add
  `--ai-allow-peer <overlay range or client addresses>` as defence in depth
  (the peer is the client on the DNAT path).

Verify from a client on the overlay (`503`, then `401`/`200`) and from outside
it (no answer).

### 3. A reverse proxy with HTTPS (required for vendor-cloud assistants)

TLS terminates at the proxy, which forwards the AI routes to the hub. Tested
examples: `custom/examples/ai-proxy/nginx.conf` and `Caddyfile`.

```yaml
services:
  monitor:
    command: [..., --ai-listen, 0.0.0.0:28082]
    # no AI port published: the proxy reaches monitor:28082 on the Docker network
  proxy:
    image: caddy:2          # or nginx
    ports: ["443:443"]
    volumes: ["./Caddyfile:/etc/caddy/Caddyfile:ro", "caddy-data:/data"]
```

- 连接地址 `https://monitor.example.com`; 允许的主机名 `monitor.example.com`
  (both examples pass the client's Host through).
- The hub sees **the proxy** as every request's peer:
  - the access log shows the proxy's address; the proxy's own log has the
    client's;
  - the unknown-token lockout applies to the proxy's address, for unknown
    tokens only: a valid credential through it is always served;
  - **all proxied clients share the proxy's 32-connection limit** (the
    per-address cap): at most 32 connections from the proxy to the hub are
    open at once, whatever the number of clients behind it; further ones are
    closed at accept and counted on 外部接入. With the in-flight ceiling of 8
    concurrent queries this is not a bottleneck for normal use, but past 32
    simultaneous upstream connections the proxy's next request fails (the
    proxy answers `502`), and clients holding requests open slow the others.
    If you configure an upstream keep-alive pool, keep it well below 32 (the
    shipped examples use none); put per-client connection and rate limits in
    the proxy;
  - `--ai-allow-peer <proxy address>` makes the hub refuse anything that did
    not come through the proxy (with a fixed address on the Docker network,
    or when the proxy is on the host: the bridge gateway).
- Extra restrictions (source addresses, client certificates, a shared
  header, rate limits, CrowdSec, geo rules) belong in the proxy. The hub does
  not read or trust any header the proxy adds.
- Public exposure: read "公网暴露评审" below first.
- Verify: `curl https://monitor.example.com/api/ai/v1/` → `401`; with the
  token → `200`; with `Host:` another name → `403`; a path outside the AI
  routes → `404` from the proxy.

### 4. A host-managed firewall

For a host that publishes the port with Docker and wants its own firewall to
admit it only from one interface (typically a VPN). Example, not a
prerequisite: `custom/examples/ai-firewall/` (`monitor-ai-firewall.sh`, a
systemd unit loading it before Docker, a 5-minute check timer). It drops new
connections whose original destination port is the AI port unless they
arrive on `AI_IFACE`, IPv4 and IPv6, either in its own nft table (any Docker
backend) or at the top of `DOCKER-USER`.

```sh
sudo install -m 0755 monitor-ai-firewall.sh /usr/local/sbin/
sudo install -m 0644 monitor-ai-firewall.service monitor-ai-firewall-check.service \
  monitor-ai-firewall-check.timer /etc/systemd/system/
# set AI_IFACE=<your interface> in both .service files (no default)
sudo systemctl daemon-reload
sudo systemctl enable --now monitor-ai-firewall monitor-ai-firewall-check.timer
sudo AI_IFACE=<your interface> /usr/local/sbin/monitor-ai-firewall.sh verify   # must print OK
```

Install and verify it **before** publishing the port. Failures are visible
(`systemctl --failed`, `verify` exits 1). Removing it: `systemctl disable
--now` the timer and the unit (stopping the unit removes the rule).

### 5. Local access

`--ai-listen 127.0.0.1:28082` with the hub on the host network, or no port
publication and `docker exec`/an SSH tunnel
(`ssh -L 28082:127.0.0.1:28082 hub`). Only processes on that machine (or the
tunnel's) reach it.

### Failure modes

| Event | Result |
|---|---|
| The AI port cannot be bound (taken, an address not yet present) | 外部接入 shows 监听失败 and why; retried every minute; monitoring unaffected |
| The VPN or overlay goes down | Its clients cannot reach the port; nothing to reload when it returns; monitoring unaffected |
| The example firewall rule fails or is flushed | `systemctl --failed` / `verify` show it; the timer re-applies it within 5 minutes; `--ai-allow-peer`, if set, still holds |
| A flood of AI requests, valid or not | Refused cheaply and bounded by the limits above; monitoring keeps priority (measured below) |
| A credential leaks | Revoke it; the next request with it fails |
| Unsure what is happening | 紧急停用: every AI request gets `503` at once |

Tested by the `custom-ai-isolation` workflow on disposable runners and a KVM
guest:
- no source restriction;
- `--ai-allow-peer` alone;
- the example rule on both Docker firewall backends, in both modes;
- IPv4 and IPv6, spoofed forwarding headers;
- restarts, real reboots, the overlay interface removed and restored;
- nginx and Caddy with TLS;
- custom.12 to custom.13 and back on one volume;
- every restore path.

## 从 custom.12 升级 (credentials from before custom.13)

custom.12 served a credential only:
- on a listener it would start: a specific address, or a wildcard **with**
  `--ai-allow-peer`; and
- for its stored *reach*, which was always `private` in practice.

custom.13 removes reach from authorization. So that no existing credential
silently gains access it did not have, every credential issued before
custom.13 stays within custom.12's boundary until an administrator acts:

| custom.13 listener | Old credential, unconfirmed | Old credential after 确认 | Credential issued by custom.13 |
|---|---|---|---|
| A wildcard with `--ai-allow-peer`, or a specific address | served (as in custom.12) | served | served |
| A wildcard **without** `--ai-allow-peer` (custom.12 never started this) | `403`, logged `legacy_network` | served | served |

- 外部接入 lists them as **待确认**, with a banner saying whether the current
  listener still serves them.
- **确认** keeps the secret, scopes and nodes, and records the confirmation in
  the access log. If you are not sure a secret has stayed private, **轮换** or
  issue a new one instead.
- Nothing is migrated: the stored records keep their fields, and custom.13
  adds a `model` field that custom.12 ignores.

**Rolling back to custom.12** works without a data change: custom.13 still
writes `reach: ["private"]` into every credential it issues, which is what
custom.12 requires. custom.12 does need `--ai-allow-peer` again on a wildcard
listener (without it, it does not start its AI listener; monitoring runs);
custom.13 adds no new option. Confirmations survive a rollback and the next
upgrade. Tested in CI with the published
custom.12 image in both directions.

## Grok 与 xAI (static-token MCP)

Grok Bot and the xAI API run in xAI's cloud: they need the hub reachable from
the Internet, so use scenario 3 (HTTPS reverse proxy) after reading
"公网暴露评审". Issue a credential for them alone: MCP only, the nodes and
scopes they need, a short expiry and a modest rate.

The xAI API's remote MCP tool (Responses API) takes the server URL and a
token that xAI puts into the `Authorization` header:

```json
{ "type": "mcp", "server_url": "https://monitor.example.com/mcp",
  "server_label": "monitor", "authorization": "<the credential>" }
```

xAI's documentation does not say whether it adds the `Bearer ` scheme; the
hub accepts the header with or without it. The native SDK takes
`extra_headers={"Authorization": "Bearer …"}` instead. Keep the credential in
the bot's secret store, never in prompts or code. Transport: Streamable HTTP
(the hub answers JSON; no session).

**Verified:** Grok Bot, with real traffic, by the owner in production
(custom.13 behind an HTTPS reverse proxy, December 2026): it lists and calls
the tools with its own credential. **Not tested:** the xAI API's remote MCP
tool and the Grok app. The protocol path is the same one tested with Claude
Code and the official MCP Python SDK, and through nginx and Caddy in CI.

## 公网暴露评审 (gate G-P)

Reviewed for custom.13 (`reviews/custom13/REPORT.md`, owner's folder). The
question: can the AI listener face untrusted networks without endangering
monitoring, and on what conditions?

**Verdict: passed for exposure through an HTTPS reverse proxy (scenario 3)
with the default global limit; not passed for direct, plain-HTTP exposure to
the Internet.** The hub stays single-process with `panic = "abort"`; the
evidence did not call for a separate process.

### Acceptance criteria and results

| # | Criterion | Result |
|---|---|---|
| P1 | No panic and no `500` from malformed input | **Pass.** 100,000 seeded router-level inputs (MCP JSON-RPC mutations, 5,000-deep nesting, batches, bad versions and `_meta`, random bodies, queries, ids, `Authorization` values) and 25,000 malformed-HTTP connections over real sockets; clippy forbids `unwrap`, `expect`, `panic!`, indexing and string slicing in `src/ai/`; rmcp's request path reviewed (static responses only, one guarded `unreachable!`). One defect found and fixed: a truncated MCP body was a `500`. |
| P2 | Resources bounded under unauthenticated load | **Pass** (custom.12: fail). ≤ 256 connections, ≤ 32 per address; peak RSS 31–40 MiB under every attack (custom.12: 65 MiB and one descriptor per attacker connection, without limit). |
| P3 | Monitoring continues in every scenario; agent ping and main-listener p99 ≤ 100 ms | **Pass.** 0 errors on the main listener and the hub alive in every run. Worst single-run p99: agent WebSocket ping 63 ms (slowloris), main listener 61 ms (malformed flood); medians over the repeated rounds 2.5–3.0 ms and 16–24 ms. |
| P4 | Inspection under unauthenticated floods (≥ 2,000 req/s) ≤ 1.5× its baseline | **Pass.** 1.39× at 2,700 unknown-token req/s, 1.33× at 3,400 malformed req/s (median of 3 rounds). |
| P5 | A legitimate assistant keeps being served during unauthenticated floods and a single-address slowloris | **Pass.** No connection error or `503` for it. **Fails against a distributed slowloris** (50 addresses × 30 trickling connections): the AI listener, not monitoring, is denied. Absorbing that is the proxy's job (nginx and Caddy read requests before forwarding them). |
| P6 | HTTPS proxies, Host/Origin, forwarded-header spoofing | **Pass.** nginx and Caddy in CI, every probe as expected. |
| P7 | Credential confidentiality and authorization isolation | **Pass**, given HTTPS: tokens only in `Authorization`, never in URLs or logs; the node, scope and secret-scan suites pass. Over plain HTTP the token crosses the network in the clear, so the Internet needs TLS. |

### Measured (500 nodes, a 2-vCPU KVM guest, musl release builds)

Attackers ran as separate processes at the lowest priority, as remote clients
would not compete for the hub's CPU; inspections ran back to back throughout,
so the baseline is already a loaded hub. Medians of three rounds,
custom.12 / custom.13:

| Scenario | Attack req/s | Inspection (vs baseline) | Main p99 | Agent ping p99 | Legitimate assistant answered | RSS max | Open fds max |
|---|---|---|---|---|---|---|---|
| baseline | — | 1.80 / 1.75 s | 17 / 16 ms | 2.6 / 2.8 ms | 174 / 174 | 21 / 21 MiB | 24 / 28 |
| unknown tokens, 2,000 addresses | 1,847 / 2,728 | 1.22× / 1.39× | 23 / 17 ms | 3.0 / 2.5 ms | 137 / 139 | 31 / 35 MiB | 34 / 38 |
| malformed HTTP | 2,367 / 3,398 | 1.20× / 1.33× | 22 / 20 ms | 2.6 / 2.6 ms | 139 / 137 | 32 / 40 MiB | 33 / 38 |
| valid credentials ignoring 429, global limit at its maximum (10× default) | 1,233 / 1,159 | 1.66× / 2.07× | 24 / 23 ms | 3.6 / 2.7 ms | 9 / 59 | 29 / 30 MiB | 35 / 44 |
| all of the above + slowloris | 1,412 / 1,747 | 1.76× / 1.58× | 27 / 24 ms | 3.4 / 3.0 ms | 52 / 136 | 65 / 31 MiB | 1,535 / 72 |

- custom.13 refuses cheaply enough that the attackers reached about 45 %
  more requests per second, using about 40 % less hub CPU per refusal.
- The valid-credential row is load the hub actually serves (heavy 500-node
  queries) at the largest allowance an administrator can set. Its cost is
  set by the global limit: keep the default (300/min) for public exposure.
  custom.13's extra answers there are the fixed rate order (a credential past
  its own rate no longer spends the shared allowance).
- Slowloris, single address (1,500 connections): custom.12 held 1,524
  descriptors and 60 MiB; custom.13 61 descriptors and 27 MiB, and the
  legitimate assistant was served throughout.
- Idle cost of the change: +0.3 MiB RSS; binary +36 KiB (amd64).

### Conditions for public exposure

1. **HTTPS reverse proxy** in front (scenario 3); the AI port itself not
   published to the Internet.
2. The proxy keeps its defaults for reading requests before forwarding them,
   and its own connection and timeout limits; add per-address rate or
   connection limits there for anything larger than a personal deployment.
3. Global limit at the default (300/min) or lower; one credential per
   assistant, MCP only for cloud assistants, the nodes and scopes they need,
   short expiry.
4. 允许的主机名 lists the public name; 连接地址 is the `https://` URL.
5. Watch 访问日志 and the security notices; 紧急停用 is immediate.

### Remaining risks

- **`panic = "abort"`** stays: a panic anywhere in the process stops
  monitoring until the container restarts (`restart: unless-stopped`; agents
  reconnect by themselves). Reduced, not removed: the AI code cannot use the
  panicking constructs, the fuzzing found none, and the crate's
  `unwrap_used` lint covers the shared modules the queries call. A switch to
  `unwind` would not by itself isolate anything (a poisoned lock or a
  half-written state survives it) and was not made.
- **A separate process** would isolate memory and crashes, at the cost of a
  second binary or mode, IPC for every query, and a second deployment unit.
  Not done: every scenario left monitoring within the criteria above.
- **Distributed slow clients.** Slow or idle connections from many
  addresses (measured: 50 addresses × 30 trickling connections) fill the 256
  connection slots and deny the AI listener to legitimate assistants for as
  long as they last. Monitoring is not affected. The hub cannot tell these
  apart from slow legitimate clients; a reverse proxy that reads whole
  requests before forwarding (both examples do) or the network must absorb
  them. This is one reason direct plain-HTTP Internet exposure did not pass.
- **Proxied clients share one address.** Behind a reverse proxy every client
  is the proxy to the hub: one 32-connection limit and one unknown-token
  lockout (for unknown tokens only) for all of them. Per-client limits belong
  in the proxy.
- **Valid-credential load.** Requests with valid credentials are real work:
  clients ignoring `429` at 10× the default global limit slowed inspection
  2.07× in the benchmark. Keep the global limit at the default (300/min) or
  lower, and give each assistant a modest per-credential rate.
- **Benchmark limitations.** One 2-vCPU KVM guest, 500 synthetic nodes,
  attackers on the same machine (separate processes at nice 19, so they also
  compete for its CPU), 40 s per scenario, three rounds for the floods and a
  single run for the slowloris scenarios. Not measured: a 1-vCPU host, loads
  longer than 40 s, real Internet latency and packet loss, a reverse proxy
  in the measured path (the proxy was tested for behaviour in CI, not for
  load), larger fleets, real xAI or Grok traffic. Figures elsewhere may
  differ; the criteria and the tools to re-run them are in the review
  folder (`bench13.py`).

## Dependencies

`rmcp` 3.13 (the official MCP SDK), with `default-features = false` and only
the features `server` and `transport-streamable-http-server`.

- It is stateless: no session store, no SSE keep-alive, JSON replies.
- It adds no HTTP client, no OAuth, and no second major version of `reqwest`,
  `rand` or `hyper`.
- Origin validation stays on with an empty allow-list, as a second layer.
