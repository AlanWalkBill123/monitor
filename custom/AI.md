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
| **Whole-disk or VM snapshot rollback** | **Not detectable** by the hub: the database and the state file roll back together. Follow the procedure below. |

### After a whole-machine (VM or disk snapshot) rollback

A snapshot brings back everything as it was when it was taken, including:
- every credential that was valid then, even if it has been revoked since;
- the switch, so if the integration was enabled at that moment it is enabled
  again at boot.

The hub cannot tell this from a normal restart. Until you act, those
credentials work again over the private NetBird route; a public route does
not exist in custom.12. Required procedure, as soon as the restored machine is
up:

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

## Production setup (生产环境部署)

### Layers

| Layer | What it does | If it fails |
|---|---|---|
| 1. Host firewall (`custom/ai-firewall/`) | Drops new connections to the AI port unless they arrive on `wt0`, IPv4 and IPv6. It is loaded before Docker at boot and re-checked every 5 minutes. | The unit or the check fails visibly (`systemctl --failed`, the journal). Layer 2 still holds. |
| 2. The hub's peer check (`--ai-allow-peer`) | Closes every connection whose **TCP peer** is outside the listed ranges before reading a byte, so the peer gets no HTTP answer. **Mandatory**: a wildcard `--ai-listen` without it does not start the AI listener at all (monitoring runs, 外部接入 shows why). | — |
| 3. NetBird access control | Decides which peers can reach the hub's port 28082 at all. | Layer 2 still lists the allowed peer addresses. |
| 4. Credentials | A bearer token per assistant, with its nodes, scopes, expiry and rate. The integration is **off** until switched on in 外部接入. | — |

### Before you start

- Upgrade to the custom.12 image **without** any `--ai-*` flag first (a
  drop-in image change, `custom/DEPLOYMENT.md`). Check monitoring as usual.
  Nothing about AI exists yet.
- You need root on the hub host and a second machine **outside** NetBird
  (another server, or a phone hotspot), to test from the public Internet.

### Step 1 — Record the host (read-only)

```sh
docker info 2>/dev/null | grep -iE 'firewall backend|server version'
iptables -V; nft --version
ip -4 addr show wt0          # the hub's NetBird address, 100.x.y.z
docker ps --format '{{.Names}}  {{.Ports}}'
ss -ltn 'sport = :28082'     # must list nothing
```

Keep this output: it is what the rollback returns to.

### Step 2 — Install and verify the host firewall, before publishing anything

From a checkout of the release tag (`custom-v1.6.0.12`):

```sh
sudo install -m 0755 custom/ai-firewall/monitor-ai-firewall.sh /usr/local/sbin/
sudo install -m 0644 custom/ai-firewall/monitor-ai-firewall.service \
  custom/ai-firewall/monitor-ai-firewall-check.service \
  custom/ai-firewall/monitor-ai-firewall-check.timer /etc/systemd/system/
sudo systemctl daemon-reload
sudo systemctl enable --now monitor-ai-firewall monitor-ai-firewall-check.timer
sudo /usr/local/sbin/monitor-ai-firewall.sh verify     # must print OK
sudo /usr/local/sbin/monitor-ai-firewall.sh status
systemctl --failed                                     # must not list monitor-ai-*
```

- If NetBird's interface is not `wt0`, set `AI_IFACE=` in both `.service`
  files before `daemon-reload`.
- `nft` mode is chosen automatically where `nft` exists. That is the case on
  Ubuntu 20.04 and later and Debian 11 and later.
- **If `verify` does not print OK, stop here.** Do not add the port to
  Compose. `status` shows which part is missing.
- Docker's **nftables** backend (`"firewall-backend": "nftables"` in
  `daemon.json`) does not enable forwarding itself. The host must set
  `net.ipv4.ip_forward=1` and, with IPv6 on, `net.ipv6.conf.all.forwarding=1`,
  or Docker does not start. The iptables backend sets these itself. The rule
  works the same on both backends.

### Step 3 — Restrict NetBird peers

- **The hub's own list.** In `--ai-allow-peer`, name the NetBird addresses of
  the machines that will run assistants, one `/32` each (`netbird status`
  shows a peer's address). That is better than the whole `100.64.0.0/10`.
- **NetBird access control (dashboard → Access Control):**
  - put those machines in a group, for example `monitor-ai-clients`;
  - add a policy from that group to the hub's peer: protocol TCP, port 28082;
  - if the default policy (all peers to all peers, all ports) is still on,
    any peer can reach 28082. Layer 2 then refuses peers that are not listed.
- **Never** add Docker's bridge range (172.16.0.0/12 and similar) to
  `--ai-allow-peer`. Traffic that went through `docker-proxy` carries the
  bridge gateway as its peer, so it would then be admitted.

### Step 4 — Docker Compose

Add to the existing `monitor` service. Keep your image line (now
`:v1.6.0-custom.12`), your volume, your environment, your existing ports and
any existing `command:` entries:

```yaml
services:
  monitor:
    image: ghcr.io/alanwalkbill123/monitor:v1.6.0-custom.12
    # restart:, volumes:, environment: unchanged
    command:
      # existing entries (e.g. --site …) stay here, then:
      - --ai-listen
      - 0.0.0.0:28082
      - --ai-allow-peer
      - 100.64.12.34/32        # a client's NetBird address; repeat the pair per client
    ports:
      - "28081:28080"          # your existing publication, unchanged
      - "0.0.0.0:28082:28082"  # explicit IPv4: Docker creates no IPv6 publication
```

```sh
docker compose up -d monitor
docker compose logs --tail=20 monitor | grep -i 'AI listener'   # "AI listener on 0.0.0.0:28082"
```

- **Not the NetBird address in `ports:`.** With NetBird down at boot, Docker
  could not bind it, and the whole container, monitoring included, would not
  start.
- The integration is still **switched off**: every AI request gets 503 until
  step 6.

### Step 5 — Verify, before switching it on

From the **outside** machine (not a NetBird peer), replace the addresses with
the hub's public ones:

```sh
curl -sv --max-time 5 http://<public-ipv4>:28082/api/ai/v1/        # must time out
curl -sv --max-time 5 -g 'http://[<public-ipv6>]:28082/api/ai/v1/' # must time out or be refused
curl -s -o /dev/null -w '%{http_code}\n' --max-time 5 http://<public-ipv4>:28081/   # your main port: as before
```

**Any HTTP status on 28082 from outside is a failure.** Run 紧急停用 or remove
the port line, then check step 2.

From an **allowed NetBird peer**:

```sh
curl -s -o /dev/null -w '%{http_code}\n' http://<hub-netbird-ip>:28082/api/ai/v1/   # 503: reachable, switched off
```

On the hub host:

```sh
sudo nft list table inet monitor_ai    # the drop counters rose with the outside attempts
```

### Step 6 — Switch on and connect

1. In 外部接入, click 新建凭据 for each assistant, then 启用.
2. From the peer:
   ```sh
   curl -s -o /dev/null -w '%{http_code}\n' http://<hub-netbird-ip>:28082/api/ai/v1/   # 401
   curl -s -H "Authorization: Bearer $MONITOR_AI_TOKEN" http://<hub-netbird-ip>:28082/api/ai/v1/   # 200
   ```
3. Connect the assistant with the recipe in 连接说明. The token goes in an
   environment variable, never on a command line.
4. Optionally, `docker compose restart monitor` and repeat the outside checks.

### Failure modes

| Event | Result |
|---|---|
| The firewall unit fails at boot, or the rule is flushed | `systemctl --failed` lists it; the check timer re-applies the rule within 5 minutes. Meanwhile layer 2 closes outside connections without an answer. |
| `--ai-allow-peer` forgotten | The AI listener does not start; 外部接入 shows 监听失败 and the reason; monitoring is unaffected. |
| NetBird down, or `wt0` gone | The AI port is unreachable; monitoring is unaffected; nothing has to be reloaded when NetBird returns. |
| The AI port is taken by another process | 外部接入 shows 监听失败; the hub retries every minute; monitoring is unaffected. |
| A credential leaks | Revoke it in 外部接入; the next request with it fails. |
| Something is wrong and you are not sure what | 紧急停用: every AI request gets 503 at once. |

All of these were tested on disposable runners and a KVM guest by the
`custom-ai-isolation` workflow, using `scripts/custom-ai-isolation-test.sh`:
- IPv4 and IPv6, with spoofed `X-Forwarded-For` and `X-Real-IP`;
- both Docker firewall backends, and both rule modes;
- `docker restart` and `systemctl restart docker`;
- NetBird down, including the hub started without it;
- a flushed rule (`verify` fails, `apply` restores it);
- the listener refusing a wildcard without `--ai-allow-peer`;
- real reboots.

NetBird itself was simulated by a veth named `wt0`.

### Rollback

- **AI only (keep custom.12):**
  1. 外部接入 → 紧急停用 (immediate).
  2. Remove the `--ai-*` entries and the `28082` port line, then
     `docker compose up -d monitor`.
  3. Then the firewall:
     `sudo systemctl disable --now monitor-ai-firewall-check.timer monitor-ai-firewall`
     (stopping it removes the rule), delete the four installed files, and run
     `systemctl daemon-reload`.
  4. Optionally, 外部接入 → 设置 → 删除全部接入数据.
- **To custom.11:**
  1. Do the above first. custom.11 refuses the `--ai-*` options and would
     not start with them.
  2. Then follow `custom/DEPLOYMENT.md`.
  3. The `ai*` setting rows stay inert.

## Measured cost (custom.12, musl release builds, loopback)

The benchmark used the throwaway fixtures, 60 s per phase, with the AI limits
at their maximum (3,000/min globally, ten times the default) and ten clients.
The main listener was probed every 100 ms with a read and a write through the
writer connection, and five daily inspection reports were built.

| | 6 nodes | 500 nodes |
|---|---|---|
| Idle RSS, custom.11 → custom.12 | 8.1 → 9.8 MiB | 16.0 → 17.7 MiB |
| Inspection daily build, custom.11 / custom.12 under AI load within the limits | 16 / 16 ms | 1.37 / 1.49 s (+9 %) |
| Main listener p99, custom.11 / within the limits | 2.7 / 3.9 ms | 16 / 26 ms |
| AI answers within the limits | 57 /s | 44 /s (the hub at about 1.2 cores) |
| Peak RSS under load | 12 MiB | 29 MiB |
| **Clients flooding past 429**: inspection, main p99 | 39 ms, 15 ms | **4.6 s (3.4×), 53 ms** |

Binary: amd64 +1.65 MiB (rmcp about +1.10 MiB of it), arm64 +1.26 MiB.

## Remaining risks before any public exposure (custom.13)

- **Rejected requests cost CPU.** Refusals are cheap, but a client that
  ignores 429 at about 2,000 requests/s slowed the 500-node inspection build
  3.4× in the benchmark.
  - Privately this needs a NetBird peer and a valid token or address.
  - A public route needs limits in front of the hub as well: the NetBird
    proxy's IP allow-list (for example the assistant vendor's egress
    addresses), CrowdSec, or geo rules; a lower global limit; and possibly a
    separate process (below).
- **`panic = "abort"`.** The AI listener shares the hub's process: a panic in
  AI code, or in `rmcp`'s request parsing, would stop monitoring with it.
  - Evidence so far:
    - no `unwrap`, `expect` or `panic!` in `src/ai/`;
    - 1,500 seeded random inputs gave no 500 and no panic;
    - the malformed-request suite;
    - the load runs.
  - Not covered: `rmcp`'s internals beyond what the HTTP fuzzing reaches, and
    production logs, which do not exist yet.
  - Gate G-P reviews this before custom.13. The options are to accept,
    `panic = "unwind"` with `catch_unwind`, or a separate AI process.
- **Shared addresses.** Behind a public proxy every client shares its
  address. The unknown-token lockout never blocks a valid credential, but
  per-address accounting becomes coarse.
- **Snapshot rollbacks** revive old credentials until 全部作废 (above).
- **Prompt injection.** Node names, notes and service text are user-entered
  and reach the assistant as data. No tool can act, so the worst case is a
  misleading answer.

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
