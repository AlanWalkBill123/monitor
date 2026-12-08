# 暴露面监控 (Phase 11)

Which TCP ports listen and which UDP ports are bound on each opted-in node,
held against a baseline the administrator accepted, with a bounded history of
changes and optional notices. Admin-only. The feasibility study behind it:
`reviews/phase11-feasibility/REPORT.md` (outside the repository).

## What it is, and what it is not

Three things are kept apart everywhere, page and messages alike:

| | Source | Meaning |
|---|---|---|
| **本机监听** (local observation) | the node's agent, from its own socket tables | a socket bound to an address. **Not proof of public reachability**: a firewall, a provider's security group or NAT may block it. **A missing socket is not proof of inaccessibility**: Docker's DNAT carries published ports past the host firewall, a reverse proxy hides what is behind it. |
| **访问方式** (declared) | 资产管理 → 服务清单, typed by the administrator | how a service is meant to be reached (public, reverse proxy, overlay, private, loopback) |
| **外部可达性** (external reachability) | nothing | not tested. No port scanner, no third-party scanning service, no address submitted anywhere. |

There is no security score. Messages say 本机监听, never 公网开放.

## Agents

| Agent | Collects | Shown as |
|---|---|---|
| Official Linux agent (any version) | nothing | 不支持 — never "0 ports" |
| Custom Linux edition (`custom-linux-v*`, agent `custom/LINUX.md`) | when root set `MONITOR_EXPOSURE=1` on the node | 未开启 until then |
| Windows agent from 1.3.0.2 | when an Administrator ran `install --exposure on` | 未开启 until then |

The hub can neither switch collection on nor change what is collected. It
learns from the hello (`features: ["exposure.v1"]`, `exposure: "on"|"off"`,
`edition`) whether an agent can collect and whether its administrator
switched it on. It announces `capabilities.exposure` so agents send nothing to
a hub that cannot read it; the only thing it sends back is `exposure.resync`.

## Protocol (agent → hub)

`exposure.snapshot` (on each new connection, and whenever the collection's
digest changes) and `exposure.fresh` (a new collection identical to the last
snapshot of the connection), every 15 minutes:

```json
{"v":1,"run":"<16 hex, per agent process>","seq":7,"at":1765180800,"status":"ok","reason":"",
 "scope":"net:[4026531840]","check":"ok","sources":[["tcp","ok"],["tcp6","ok"],["udp","ok"],["udp6","ok"]],
 "truncated":false,"rows":120,"eph":[32768,60999],"cost_us":1500,"n":19,"digest":"<sha256>",
 "endpoints":[["t","0.0.0.0",22,1,0],["u","::",51820,1,1]]}
```

`endpoints` (snapshot only): protocol `t`/`u`, local address, port, sockets
sharing it, ephemeral-range flag. Nothing else: no process, PID, user,
command line or remote address.

| Status | Meaning | May establish a disappearance |
|---|---|---|
| `ok` | complete, this agent's own namespace | yes |
| `partial` | cut short (1,024 endpoints, 2 s, a malformed row) | no; what it lists counts as seen |
| `denied`, `unsupported`, `failed`, `scope_unknown` | not readable, hidden, broken, or not provably this namespace | no |

**Validation** (`exposure::parse`): fixed types; at most 70 KiB and 1,024
endpoints; protocol, port 1–65535, socket count, flag; addresses parsed and
re-printed canonically (`::ffff:a.b.c.d` stays distinct); no duplicates;
status, check and source names from fixed lists; printable bounded text;
the ephemeral flag recomputed by the hub from the declared range. Frames
faster than one per 20 s per connection are dropped.

**Order and replay** (`exposure::apply`): a collection is identified by
(`run`, `seq`). The same run must move forward; a new run (restarted agent)
must not be older than what is held; `at` must lie within 1 h behind and 2 min
ahead of the hub's clock. The same collection again (a reconnect resends it)
never counts twice. A `fresh` whose digest the hub does not hold triggers
`exposure.resync`, which the agent honours at most every 5 minutes.

## Confirmation

| Change | Needs |
|---|---|
| A new endpoint (TCP, or UDP outside the ephemeral range) | seen in **2 independent collections** |
| A new UDP binding in the ephemeral range | seen in **4** in a row (temporary client sockets never get there) |
| A disappearance | absent from **2 complete** (`ok`) collections in a row |

Independent: distinct (run, seq) and at least 240 s after the previous counted
collection. A partial collection advances presence but never absence. A
namespace change (`scope`) records 命名空间变化 and restarts tracking from the
next complete collection, without a flood of new or gone events; the baseline
is kept.

The **first complete collection** becomes the baseline, marked 初始基线待审核,
with one 初始基线 record and no notice. After that the baseline changes only
by the administrator: 接受为预期, 移出基线, 标为必需, notes, 标记已审核. A
change never enters the baseline by itself.

| Kind | When | Notified by default (once notices are on) |
|---|---|---|
| 新监听 `new` | confirmed, not in the baseline, not loopback | TCP yes; UDP yes |
| 绑定范围扩大 `broadened` | same protocol and port, a broader address than before (loopback < link-local < private/overlay < public < wildcard) | yes |
| 新的仅本机监听 `new_loopback` | loopback only | no (recorded) |
| 绑定地址变化 `rebound` | another address, not broader | no |
| 基线内重新出现 `returned` | a baseline endpoint back | no |
| 消失 `gone` | 2 complete collections without it | no; optional for 必需 endpoints |
| 开启采集 / 关闭采集 | the hello changed | no |

Offline nodes, disabled collectors, stale, partial or failed collections never
produce a disappearance or a recovery.

## Notices

Off by default (`exposure_config.enabled`). Plain text for every channel, the
same contract as Phase 10: Telegram (3,800 UTF-16 units, no parse mode) and
the webhook (1,900 bytes, e.g. WeCom). One message per channel per minute
holds every pending change, grouped by node, cut with a pointer to the panel.
Channels are chosen in the page's 通知设置 (`exposure_config.channels`, kept
out of `inspect_config` so a rollback to custom.7 still parses that); with
巡检报告's automatic retry on, a definite failure is retried once 15 minutes
later, an uncertain one never; each change records
its delivery per channel. A cooldown (24 h by default) suppresses the same
endpoint and kind. Example (webhook):

```
🔎 暴露面变化 1 项
【web-1】
• 新监听 TCP 0.0.0.0:8080（所有地址），不在预期基线中
  首次看到 12-08 14:00，12-08 14:15 第 2 次独立采集确认

说明：以上是节点本机的监听观测，不代表公网可达；未监听也不代表无法访问。请在面板「暴露面监控」确认，或接受为预期端点。
```

## Storage

All in the existing `setting` table; `SCHEMA_VERSION` stays 15.

| Key | Holds | Size |
|---|---|---|
| `exposure:node:<id>` | hello facts, the last view (≤ 1,024 endpoints), confirmation state, baseline (≤ 1,024), cooldown marks | 1–3 kB for 10–20 endpoints (measured); 304 kB at every limit (1,024 long IPv6 endpoints, all confirmed and in the baseline) |
| `exposure:log:<ts>-<node>-<n>` | one change, with its delivery records | ~0.3 kB, ~0.6 kB when sent |
| `exposure_config` | notice settings | < 0.2 kB |
| `exposure_outbox` | change keys awaiting a notice | ≤ 500 keys, usually empty |

History: 90 days by default (7–365), at most 20,000 rows; rows of deleted
nodes and node records of deleted nodes are pruned hourly. Unchanged
collections are not copied into history: only changes are rows.

Why `setting` rows and not a table: one row per node is read and rewritten
under the writer lock (`Db::edit_node_records`) when a collection arrives,
four times an hour per node, and the history is an append-only prefix range
scanned newest-first. Neither needs an index beyond the key, and a table would
need a schema migration, which the shared counter with upstream forbids
(AGENTS.md).

A backup holds all of it. A hub restored from a backup holds an older (run,
seq); the agents' next collections are newer and are taken.

## Service metadata (Phase 7 service list, extended)

Per service, optional, typed by hand: software or project, installation
method, version, version source (已安装包版本 / 已核实运行版本 / 手动声明 /
未知), last verification date, image reference and digest, 访问方式, an
official project or advisory link, importance. Stored in
`asset:svc:<id>` beside the asset record (which custom.7 parses with
`deny_unknown_fields`, so it is left as it was).

- `latest` / `stable` are refused as versions; an image tag of `latest` is
  flagged as no version; a digest identifies an image, not its application
  version; an installed package version is what is on disk, not necessarily
  what runs; a version older than 90 days, or with no check date, is 待复核.
- The node's OS, kernel and agent version, which the hub already has, are
  shown beside the list.
- No package enumeration, no executable version probes, no HTTP version
  probes. Automated lookups are deferred.

## The custom Linux edition through the hub

`/agent/custom/<file>` relays the release named in `custom-linux-agent.pin`
(empty until a signed release exists): each manifest by its SHA-256, each file
by the size and hash its manifest names, each binary by its ELF machine. It
is a convenience for nodes that cannot reach GitHub; the trust anchor is the
node's own signature check (agent `custom/LINUX.md`). The official
`/agent/{arch}`, its key and `install.sh` are untouched. The update page
leaves custom-edition nodes (four-part versions on Linux) out of the official
upgrade command, which would replace them with the official agent.

## Measurements

Measured in Phase 11 (review report for details):

- Agent: one collection costs 1–3 ms with up to 1,000 listeners and ~60 ms
  with 20,000 established connections besides (it reads every TCP row);
  peak RSS of a collection 1.2–2.4 MB under the unit's 64 MB cap; the
  running agent with collection on holds ~0.26 MB more than without.
- Wire: a snapshot of 20 endpoints is under 1 kB, of 1,024 IPv4 endpoints
  27 kB, of 1,024 long IPv6 endpoints 58 kB; when nothing changes, one
  ~0.45 kB `fresh` every 15 minutes (~43 kB a day per node).
- Hub: a maximal snapshot is parsed, applied and stored in 5–8 ms.

## Limits

- Local observation only (above). Docker-published ports are visible through
  `docker-proxy` or Docker 28's placeholder socket; with the userland proxy
  off on older Docker they may be invisible. Container ports without `-p`,
  other network namespaces and services behind a reverse proxy are invisible.
- No process attribution: a socket is not tied to a program.
- An agent with a stolen token can describe its own node falsely; it cannot
  affect another node.
