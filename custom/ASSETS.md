# VPS asset management (Phases 7 and 7.1) and the analytics roadmap (Phases 8–10)

Status:
- Phase 7 was released in custom-v1.6.0.3.
- Phase 7.1 (unified currency, recovery projects, payments, collection
  reminders, cash-flow calendar; §12–§18) was released in custom-v1.6.0.4.
- Phases 8–10 were released in custom-v1.6.0.5–7; their own documents
  (`ANALYSIS.md`, `NETWORK.md`, `INSPECT.md`) supersede the roadmap below.
  The future service inventory is designed in `custom/INVENTORY.md`.

Sections 3–7 describe Phase 7 as released. Where Phase 7.1 changed it, §12–§18
say so.

Legend:
- **[C]** confirmed by reading this repository's source
- **[A]** assumption that still has to be verified
- **[R]** recommendation

## 1. Starting point

| | State on 2026-12-06 |
|---|---|
| Hub `custom` | `9d16b15`, released as `custom-v1.6.0.2` / `v1.6.0-custom.2` |
| Upstream baseline | `v1.6.0` (`c08d61f`). `upstream/main` has no commits after it, and no newer release exists |
| Agent | `custom` on upstream `v1.3.0`, Windows `custom-v1.3.0.1`. **Not touched by Phase 7.** |
| Sync branches | none open; the last `custom-upstream-sync` run reported "up to date" |

## 2. What Monitor already stores [C]

| Need | Where it lives | Notes |
|---|---|---|
| Cost | `node.price REAL` per billing cycle, `node.currency` (3 letters, upper case) | `price = 0` is both "free" and "never filled in"; the form's placeholder is 免费 |
| Billing period | `node.billing_cycle`: `monthly/quarterly/semiannual/yearly/biennial/triennial`, `<n>m` (1–1200 months) or `once` | `cycleMonths()` in `lib/format.ts`, `cycle_months()` in `main.rs` |
| Expiry | `node.expires_at` (YYYY-MM-DD, billing zone `billing_timezone`); `expires_in` computed by the hub | |
| Renewal | `addMonths(expires_at, cycleMonths(cycle))` + `PUT /api/nodes/{id}`; the fork's `RenewDialog` with stale-write guards | auto-renew: `renew_online_nodes`, switchable through `auto_renew` |
| Grouping / notes | `group_name` (public), `public_remark` (public), `remark` (private) | there is no provider field |
| Metrics history | `metric` minute rows (≤ 7 days), `metric_hour` (retention 1–365 days, default 30) | see §9 |
| Latency history | `ping_record` raw results (≤ 7 days), `ping_hour` | see §10 |
| Private key/value storage | `setting(key, value)` | the settings API is an allow-list in both directions |
| Backup | `VACUUM INTO` of the whole file; restore checks tables and columns, then copies pages | there is no per-table export or import |
| Node ids | never reissued: `next_id` keeps a high mark in `setting` (`node_id_issued`) | |

The public node list (`NodeView`) already shows `price`, `currency`,
`billing_cycle` and `expires_at` to visitors. That is upstream behaviour and
is unchanged.

## 3. Data model

### 3.1 Decision: one `setting` row per node, no schema change

Each node's asset record is a JSON document in the existing `setting` table,
under the key `asset:node:<id>`.

Why not a new table or new `node` columns:
1. **Schema versions are a single counter.** `SCHEMA_VERSION` is 15, and
   migrations run on `from < N`. If the fork stamped 16 and upstream later
   shipped its own `migrate_to_16`, every fork database would skip upstream's
   migration. That failure is silent. `AGENTS.md` forbids schema changes for
   this reason.
2. **Backup and restore need no change.** The whole file is copied, so asset
   rows travel with it. A restore validates tables and columns, and an old
   backup without asset rows is still valid; its nodes show as unclassified.
3. **Rollback needs no change.** Official and older fork builds ignore keys
   they do not read. The settings routes never return or accept them.
4. **Ids are never reused.** A record cannot be inherited by a later node.

Costs of this choice, and how they are handled:
- No foreign-key cascade. `DELETE /api/nodes/{id}` deletes the record. Rows
  orphaned by a build that does not know them (after a rollback, for example)
  are ignored on read and removed on the next asset write.
- No SQL querying inside the JSON. Phase 7 reads all records in one bounded
  range scan on the primary key; nothing filters on them in SQL.

### 3.2 The record

```jsonc
{
  "purposes": ["生产业务", "落地机"],     // 0–8 tags, each 1–16 chars; [] = 未分类
  "important": false,                      // 重要节点保护
  "intent": "undecided",                   // undecided | keep | watch | drop
  "provider": "Example Cloud",             // 0–40 chars; asset-only, private
  "free": false,                           // price 0 confirmed as free (vs not filled in)
  "notes": "",                             // 0–1000 chars, private
  "recovery": {                            // null = none configured
    "enabled": true,
    "amount": 3,                           // > 0, ≤ 1e9, at most 2 decimals
    "currency": "USD",                     // 3 letters, upper case
    "cycle": "monthly",                    // monthly | quarterly | semiannual | yearly
    "note": "出租 1 核 1G 给朋友"            // 0–100 chars
  },
  "services": [                            // 0–30 entries
    { "name": "Vaultwarden", "note": "反代在 NetBird 后" }   // name 1–40, note 0–200
  ]
}
```

- **Missing record = all defaults:** no purposes (未分类), not important,
  intent `undecided`, no recovery. Existing nodes are therefore never "unused".
- **暂无用途 is a purpose tag that must stand alone.** The hub refuses it beside
  any other tag. This is the only "unused" signal in Phase 7, and only an
  administrator sets it.
- **Cost stays in `node`.** The record holds no price, cycle, currency or expiry
  date. The only cost-related field is `free`, which says that `price = 0` means
  free rather than not entered.
- **One recovery source.** A single expected recurring amount is enough for
  Phase 7. *Phase 7.1 replaced it with recovery projects kept in their own
  rows (§13). The field is still read, so custom.3 records parse, but this
  build never writes it.*
- Strings are trimmed. Control characters are refused, except newlines in
  `notes`. Unknown fields are refused.

### 3.3 Calculations (`web-admin/src/lib/assets.ts`)

Monthly equivalent = amount ÷ months in the cycle. These are **normalised
recurring figures, not cash flow**: a $60 annual plan is $5/month even
though it is paid once a year.

| Node cost state | Rule | Shown as |
|---|---|---|
| `recurring` | price > 0, cycle of whole months | monthly = price ÷ months |
| `free` | price = 0 and `free` set | ¥0 / US$0, counts as cost 0 |
| `unknown` | price = 0 and `free` not set | 未填成本; excluded from totals and counted separately |
| `once` | cycle `once`, price > 0 | 一次性; excluded from recurring totals and listed separately |
| `unsupported` | cycle the panel cannot parse | excluded and listed separately |

Recovery status per node:

| Status | Rule |
|---|---|
| `none` | no recovery, or switched off |
| `full` | same currency, recovery ≥ cost (includes cost 0) |
| `partial` | same currency, 0 < recovery < cost |
| `mixed` | recovery currency ≠ cost currency: no ratio or net figure is computed, and the UI explains why |
| `nocost` | recovery set, but the cost is unknown, one-off or unsupported |

- **Net** = cost − recovery, in one currency. A negative net is shown in green
  as 净回血.
- **Coverage** = recovery ÷ cost, shown only when the cost is greater than 0.
- **Totals are per currency** and never converted. Each currency row sums the
  costs and recoveries recorded in it. When a node's cost and recovery are in
  different currencies, they land in different rows. The page says how many
  nodes that applies to, and that coverage is per currency.
- **Rounding:** sums are computed from unrounded values, and only displayed
  values are rounded half-up to 2 decimals (`Number.EPSILON`-guarded). The
  annual figure is monthly × 12, computed before rounding.
- **潜在节省 (potential savings)** per currency is the monthly net of nodes
  marked 到期不续, counting only nodes whose cost and recovery share a
  currency. When recovery exceeds cost, dropping the node *loses* money, and
  that shows as a negative saving.

### 3.4 Renewal calendar

- The first date is the node's real `expires_at` (实际). Later dates are
  projected (预计) by applying `addMonths(prev, months)` repeatedly. This is
  the same step the 续期 button and the dashboard's 已续费 take, so a
  projection matches what renewing would actually produce, including
  month-end clamping (Jan 31 → Feb 28/29 → Mar 28).
- One-off plans and nodes without a date have no entries. Nodes marked
  到期不续 show their real date flagged 不续, with no projections.
- Per month and currency, the panel shows expected renewal payments: the full
  cycle price, since that is what is paid on the date. Unknown-cost nodes are
  counted but not summed. 不续 nodes are excluded.
- Clicking a day lists its nodes. A real (not projected) renewal there opens
  the existing `RenewDialog`. The dialog is reused, not reimplemented.
- **Advisory only.** Nothing reads `intent` except the UI. When auto-renew is
  on, a node marked 到期不续 is flagged: "自动顺延已开启：到期后仍在线会被自动顺延".

## 4. API

| Route | Auth | Purpose |
|---|---|---|
| `GET /api/assets` | `Admin` | `{ "assets": { "<id>": listed } }` for existing nodes only. A listed record omits the free text the table never shows: `notes` becomes a boolean and `services` a count. At 500 nodes with every field at its limit this is 507 kB in 77 ms, against 13 MB in 243 ms for whole records |
| `GET /api/assets/{id}` | `Admin` | the whole record, or the defaults; 404 for an unknown node. The editor reads this, and so does the table's inline intent change before writing |
| `PUT /api/assets/{id}` | `Admin` + same-origin write check + 64 KiB body limit | replaces one record; 404 for an unknown node; 400 with a Chinese message on invalid input |
| `DELETE /api/nodes/{id}` | unchanged | also deletes `asset:node:<id>` |

Both routes sit in the panel group of `main.rs`, under the same layers as
`/api/settings`. Writes are a single `INSERT … SELECT … WHERE EXISTS (node)`,
so a node deleted at the same moment cannot leave an orphan.

## 5. UI

Navigation: 总览, 节点, **资产管理**, 延迟, … (`/admin/assets`). No
placeholders are added for later phases.

```
资产管理                                                        [货币 ▾]
┌ 月均总成本 ─┐┌ 月均回血 ─┐┌ 每月净支出 ┐┌ 回血覆盖率 ┐┌ 潜在节省 ─┐
│ US$42.50    ││ US$18.00  ││ US$24.50   ││ 42%        ││ US$7.00/月│
│ 年化 $510   ││ 年化 $216 ││ 年化 $294  ││            ││ 2 台到期不续│
└────────────┘└──────────┘└────────────┘└───────────┘└──────────┘
 (one row per currency when several are in use)
 已覆盖成本 3 · 部分回血 2 · 未回血 9 · 暂无用途 1 · 未填成本 2 · 一次性 1

[资产列表] [续费日历]
──────────────────────────────────────────────────────────────────
[全部 18][已覆盖 3][部分回血 2][未回血 9][未分类 6][暂无用途 1][重要 4]
[待决定 12][到期不续 2][需续费 3]   商家 ▾  货币 ▾  用途 ▾  搜索…
排序: 净支出 ▾
名称          商家   用途          月均成本  月均回血  月净支出  覆盖  意向  到期
★ hk-prod-1   Ex.    生产业务 落地机  $8.00     —        $8.00     —    继续  2027-01-03
  sg-share    Ex.    共享转发        $5.00     $6.00    −$1.00 ↑  120%  继续  12-20 ⚠
  la-idle     Ex.    暂无用途        $2.50     —        $2.50     —    不续  12-11
```

- **Table.** Clicking a row opens the existing node editor on a new
  **资产** tab. No second node screen is added. On narrow screens the table
  becomes stacked cards with the same fields.
- **资产 tab** in the node editor, from a new file `pages/AssetTab.tsx`:
  - purposes: suggested chips plus a custom tag field
  - important switch
  - intent segments: 未决定 / 继续持有 / 待观察 / 到期不续
  - provider
  - 免费 confirmation, shown only when the price is empty
  - recovery: switch, amount, currency, cycle, note
  - service list: name and note rows
  - private notes

  A live box shows the monthly cost, monthly recovery, net and coverage, using
  the price and cycle as currently typed on the 计费 tab. One 保存 writes the
  node, then the asset record.
- **Calendar.** A month grid with ◀ ▶ navigation. Each day shows up to three
  name chips, then "+n". Chips are dashed for 预计, struck through for 不续,
  and solid for 实际. Below the grid are the month's expected payments per
  currency, and the clicked day's node list with 已续费 on real dates. On a
  phone the grid becomes a day list.
- **Overview card.** Added to the fork's `Dashboard.tsx` under the stat row,
  per currency:
  - 月均成本 / 月均回血 / 每月净支出
  - 到期前待决定: due within the reminder window, intent 未决定 or 待观察
  - 暂无用途

  It ends with a 查看资产管理 → link.
- **Colour.** Green only for net recovery and full coverage. Amber for
  到期前待决定, 自动顺延冲突 and 未填成本. Red only for already-expired dates.
  Ordinary self-use costs are neutral, never red.

## 6. Privacy and exposure review

| Surface | Asset data present? |
|---|---|
| `GET /api/nodes` and `/api/ws`, public **and** admin | no. `NodeView` is untouched; records are served only by `/api/assets` |
| Themes, `/api/themes/*/config` | no. They use different keys (`theme_config:<short>`) |
| `GET/PUT /api/settings` | no. The reads are an allow-list, and the writes refuse unknown keys |
| Agent WebSocket, `/install.*`, `/agent/*` | no |
| Notifications | no (Phase 7) |
| Backup file | yes, like every other private setting. It is already "as sensitive as a key" (Data page warning) |
| Logs | records are never logged; refusals name the field, not its value |

- **Authorization:** both routes take the `Admin` extractor, so an unauthenticated call is 401.
- **CSRF:** the router-wide `same_origin_writes` covers the PUT.
- **XSS:** React renders text nodes only. There is no `dangerouslySetInnerHTML`. Values are stored and returned as JSON strings. Tests store `<img src=x onerror=…>` and check that it round-trips verbatim and never reaches the public frames.
- **Credentials:** the service-list editor tells the administrator not to enter passwords or tokens. The hub cannot reliably detect them, so it does not try.

## 7. Database, backup and rollback

- **No migration.** `SCHEMA_VERSION` stays 15, and no table or column is added.
- **Upgrading** from custom.2 or official v1.6.0: nothing runs. Every node
  reads as 未分类 / 未决定 / no recovery.
- **Backup and restore:** asset rows are part of the file.
  - Restoring a pre-Phase-7 backup gives unclassified nodes.
  - Restoring a Phase-7 backup into custom.2 or official v1.6.0 works; the rows sit unused.
- **Rollback** to custom.2 or official v1.6.0 is an in-place image change.
  - The rows stay and are ignored.
  - Nodes deleted while rolled back leave orphan rows, which the asset build ignores and cleans up later.
  - No backup restore is needed for the asset data. The usual auto-renew caveat for official images still applies (`DEPLOYMENT.md`).
- **Node deletion** removes the record. Re-creating a node gives a new id and an empty record.

## 8. Complexity estimate (Phase 7)

| Part | Size |
|---|---|
| `src/assets.rs` (validation, routes, tests) | ~450 lines, new |
| `db.rs` helpers (range read, conditional write, delete) | ~45 lines in one marked block |
| `main.rs` / `api.rs` hunks | 4 lines (`mod`, 2 routes, delete cleanup) |
| `lib/assets.ts` + tests | ~350 lines, new |
| `pages/Assets.tsx`, `AssetTab.tsx`, `AssetCalendar.tsx` | ~1,100 lines, new |
| `Admin.tsx`, `NodeDialogs.tsx`, `Dashboard.tsx` hunks | ~40 lines (Dashboard is fork-owned) |

## 9. Phase 8 — resource analytics (design only)

### 9.1 What the history actually contains [C]
| Tier | Retention | Per row | Not stored |
|---|---|---|---|
| raw reports | **not stored** | — | every individual sample |
| `metric` (minute) | ≤ 7 days (`DETAIL_DAYS`) | mean of the minute's reports: cpu, mem_used, swap_used, disk_used, tcp, udp, procs, net_rx/tx (rates); peaks: `cpu_max`, `net_rx_max`, `net_tx_max` | memory or disk peaks; rows written before the peak columns existed hold 0 there |
| `metric_hour` | 1–365 days (default 30) | minute-weighted means, `minutes` folded, max of the minute peaks | percentiles of anything |
| capacity | `node.mem_total`, `disk_total`: **current value only** | — | capacity history |

### 9.2 Consequences
- **Percentiles depend on the window.**
  - 24 h and 7 d: CPU and memory P95 are **of one-minute means** (label: 「分钟均值 P95」).
  - 30 d and longer: P95 **of hourly means** (「小时均值 P95」).
  - Neither is ever called a raw-sample P95.
- **Recorded peak** is `cpu_max`, the highest single report. Memory has no peak, so none is shown.
- **Coverage** is minute rows ÷ minutes in the window, or Σ`minutes` ÷ (hours × 60). A missing row means offline or no data and is never counted as 0%. Below a threshold (proposed 80%), no recommendation is made.
- **Capacity changes:** percentages use the current `mem_total`. A row whose `mem_used > mem_total` marks the window "容量可能变更过", and a recommendation is withheld. Recording capacity history would need a schema change, so it is out of scope.
- **Traffic** uses the `traffic` table's period counters, which are already reboot-safe through `boot_id`. Throughput peaks use `net_*_max`.
- **High-utilisation duration** counts minute rows with mean > threshold, or hourly rows × 60 at the hourly tier. It is labelled as an estimate from sampled means.

### 9.3 Architecture [R]
- `GET /api/analytics/resources?range=24h|7d|30d&nodes=…`, admin only. It is served from the existing read-only `reader` connection with the same `HISTORY_SLOTS` gate as the charts.
- One indexed range scan per node over the key `(node_id, ts)`. Percentiles are computed in Rust from a bounded vector: at most 10,080 minute rows or 720 hourly rows per node.
- Measure first. Precompute (a cached result per node and range, refreshed hourly with the rollup) only if 100 nodes × 30 d is above about 200 ms.
- Heatmap: 24 × 7 hour-of-week cells per node, built from the same rows in the hub's zone.
- Idle suggestion, shown as advice with its reasons listed (`lib/idle.ts`). It needs all of the following:
  - CPU P95 below X
  - memory P95 below Y
  - network below Z
  - coverage at least C
  - not important
  - no purpose other than 暂无用途 or none
  - not fully recovered
  - no explicit keep intent

  Thresholds are stored as `analytics_*` settings.

## 10. Phase 9 — network quality (design only)

### 10.1 Data [C]
- Probes are **TCP connects only**, `host:port`, configured per task. Every node assigned to a task probes the same target at the same interval. **Compatibility is therefore by task**: comparing two tasks requires the same target and interval, and is shown as a warning otherwise.
- `ping_record` holds raw results for ≤ 7 days. `latency = -1` covers a refused connection, a handshake timeout and a DNS failure; the agent does not separate them. A resolver overrun records nothing.
- `ping_hour` holds `answered`, `lost`, the **median**, `lo` and `hi` for each hour.
- Offline agents and missing reports leave **no row**, so they show up as gaps, measured against `interval`.

### 10.2 Metric availability
| Metric | ≤ 7 days (raw) | > 7 days (hourly) |
|---|---|---|
| P50 | exact | median of hourly medians (labelled approximate) |
| P95 | exact | **not available**: omitted |
| Average | exact | **not available**: hourly rows keep no mean |
| Recorded max | exact | `hi` |
| Volatility | stdev or IQR of answered results | spread of hourly medians, labelled |
| Probe failure rate | `-1` ÷ results, named 探测失败率, never 丢包 | `lost` ÷ (`answered` + `lost`) |
| Coverage | results ÷ (window ÷ interval) | Σ(`answered` + `lost`) ÷ expected |

### 10.3 Peak hours
- The peak window and its zone are settings (`network_peak`, default `19:00-23:00`, zone `Asia/Shanghai`).
- From raw rows, the split is exact.
- From hourly rows, it is exact only for zones whose offset is a whole hour. For half-hour zones the split is labelled approximate.

### 10.4 Out of scope
Traceroute, MTR, ASN data, ICMP, bandwidth tests and route switching: the agent has none of them, and adding them is an agent change.

## 11. Phase 10 — operational reports (design only)

- **Scheduling:** reuse `housekeeping` and the digest pattern of `notify::expiry_digest`: once a day after a set time in the hub's zone. A "sent for date" key in `setting` prevents repeats across restarts.
- **Delivery:** reuse `notify::channels` (Telegram and webhook) and their existing templates. No new service and no new credentials. Text is escaped for the channel's format, because asset notes are administrator text.
- **Content, each section omitted when empty:**
  - online and offline counts
  - due and overdue renewals (reusing digest wording)
  - cost and recovery per currency
  - potential savings
  - Phase 8 anomalies and idle suggestions
  - Phase 9 degradations
  - per-provider observed probe connectivity, labelled 「探测可达率」, never "uptime" or "SLA"
- **Weekly report** on a set weekday, carrying the same sections over 7 days.
- **Settings:** `report_daily`, `report_weekly`, `report_time`, `report_weekday`, validated like the `notify_*` settings.
- **Calculation parity:** Phase 7's calculations are TypeScript. Phase 10 needs them in Rust. [R] Port `lib/assets.ts` and drive both test suites from one shared JSON fixture of cases, so the two cannot disagree.

## 12. Reference projects

Checked against the repositories on 2026-12-06. Ideas only: no code, schema or
dependency was taken.

| Project | Licence | Relevant documented features |
|---|---|---|
| komari-monitor/komari | MIT | history charts; no cost or analytics features documented |
| nuomiiiii/lite (Komari fork) | MIT | cost centre (daily, monthly and yearly cost, remaining value, multi-currency totals), renewal calendar, top-N rankings, jitter and 15-minute loss ranking, daily, weekly and monthly traffic reports |
| fev125/dstatus | none stated; the current version is commercial | price, cycle, expiry, renewal forecast; TCPing with a separate evening-peak statistic |
| huilang-me/CF-Server-Monitor | MIT | price, expiry and auto-renew fields; 7-day charts; carrier latency and loss |
| vlongx/komari-theme-vlongx | MIT | fee display, remaining-value and exchange-rate panel, per-node latency history |

None documents cost recovery, P95 or heatmaps. The three NodeSeek threads
returned HTTP 403 to automated reading and were not reviewed.


---

# Phase 7.1: unified currency, recovery projects and collections

## 12. Base currency and exchange rates

### 12.1 What converts and what does not [C]

- **Stored amounts never change.** Node prices, project amounts and payments
  keep the currency they were entered in. Conversion happens in the panel
  (`lib/assets.ts`), at display time, with the rates below.
- **The base currency** is a setting, `asset_base`, default `CNY`. Totals,
  table columns and sorting use it. The original amount stays beside every
  converted one, and the per-currency totals of Phase 7 remain available as
  「按原币种查看」.
- **A missing rate is never 1.** `rateOf` returns `null`, and the amount is
  left out of the total. The page then says the total is incomplete:
  「合计不完整：缺少 HKD（1 台）…未计入，也没有按 1:1 换算」. A node whose cost
  has no rate shows its original amount with 「缺汇率」 and sorts last.
- **One currency on both sides needs no rate.** A node whose cost and every
  project share a currency gets an exact coverage ratio even when that
  currency cannot reach the base.

### 12.2 Rate sources

| Source | Stored as | Precedence | Shown |
|---|---|---|---|
| Manual | `asset_fx_manual`: `[{from, to, rate, date}]`, at most 50, one per pair, 1e-6 ≤ rate ≤ 1e6 | Wins, in either direction (the inverse is 1/rate) | 「手动 2026-12-01」 |
| Automatic | `asset_fx_cache`: `{provider, fetched_at, rates: {code: {rate, date}}}`, every rate per euro | When no manual pair exists, crossed through the euro, dated by the older of the two rates | 「自动 2026-12-07」, and 「已过期」 after 7 days |

### 12.3 Automatic rates: Frankfurter [C, checked 2026-12-07]

- The current API is **v2**, at `https://api.frankfurter.dev/v2`. v1 is
  deprecated but still served. No key, no quotas, and caching is encouraged.
  The service blends central-bank reference rates. The ECB fixes at about 16:00
  CET, other banks at their own times, and "latest" rolls over at midnight UTC.
- `GET /v2/rates` returns a flat array of `{date, base, quote, rate}`, base
  EUR. On 2026-12-07 it held 200 entries (12.6 kB), including CNY, USD, HKD,
  EUR, JPY, GBP, SGD, TWD, KRW and RUB, plus metals and tokens.
- **The hub sends nothing of its own.** It fetches exactly
  `https://api.frankfurter.dev/v2/rates`: no query, so not even the currencies
  in use. The address is a constant (`finance::SOURCE`), not a setting.
- **Client:** HTTPS only, no redirects, 10 s connect and 15 s total timeout,
  generic user agent `monitor-hub`, and a body capped at 512 KiB.
- **Validation:**
  - Every entry must have base `EUR`. One that does not refuses the whole table.
  - Only three-letter codes are kept. A rate must be finite, above 0 and below
    1e9. A date must be within the last 400 days and not after tomorrow.
  - At least 10 rates, including USD, must survive.
- **Last known good:** a failed or refused fetch leaves `asset_fx_cache` as it
  was. It records only `{at, error}` in `asset_fx_status`, with a short Chinese
  reason and never the far end's text. The panel shows the reason and the age
  of the rates in use.
- **Schedule:** fetching is **off by default** (`asset_fx_auto`).
  - When switched on, a background check runs every 30 minutes and fetches once
    a day has passed since the last good set, or six hours since a failure.
  - 「立即获取」 fetches by hand, at most once every 5 minutes (429 otherwise).
  - A hub with automatic rates off makes no outbound request.

### 12.4 Financial precision

- Amounts are entered and stored in cents and refused beyond two decimals.
- Rates are stored as published, with Frankfurter's 4–6 significant figures;
  manual ones as entered.
- Sums are taken over unrounded converted values. Only displayed figures are
  rounded, half-up to cents. Annual figures are monthly × 12 before rounding.
- IEEE doubles hold cents exactly far beyond the 1e9 ceiling, so the error
  stays below a cent per thousand items. This is a cost and recovery overview,
  not an accounting ledger, and the docs and the page say so.

### 12.5 Normalised versus cash flow

| Figure | Where | Meaning |
|---|---|---|
| 月均总成本 / 月均预期回血 / 每月净支出 / 年化 / 覆盖率 / 潜在节省 | summary, table, overview, editor | Normalised: amount ÷ months in the cycle, in the base currency. A yearly $60 is $5 every month. |
| 本月预计续费支出 / 本月预计收款 | calendar | Cash flow: the whole price or amount on the date it falls due |
| 本月已收款（实际） | calendar | Payments recorded with 已收款, on their payment date |
| 逾期未收 | calendar, reminders, table flag | Due dates before today with no confirmation, × the project amount |

## 13. Recovery projects

### 13.1 Storage, still without a schema change

Each node now has two more `setting` rows, written together in one transaction
by `Db::edit_node_records`:

- `asset:recv:<id>` holds `{version, projects: [...]}`.
- `asset:pay:<id>` holds `{payments: [...]}`.

Why there are two rows: the asset list needs every node's projects but none of
their payment histories. At 500 nodes with 20 projects and 200 payments each,
parsing the histories made the list take 1.15 s. Without them it takes 0.37–0.52 s
at that extreme, and 0.10–0.16 s for 500 nodes with 2 projects and 24 payments
each (§18).

The main record `asset:node:<id>` keeps **exactly custom.3's shape**, so a
rollback to custom.3 reads and writes it normally (§17).

### 13.2 Project

```jsonc
{
  "id": "p_3f9c0e1a2b4d5c6e",   // issued by the hub; stable
  "name": "出租 1 核 1G",          // 1–40 chars
  "counterparty": "小王",          // 0–40, optional nickname
  "amount": 30, "currency": "CNY",
  "cycle": "monthly",            // monthly | quarterly | semiannual | yearly | <n>m (1–120)
  "due": "2027-01-31",           // next payment due; null = 需配置
  "anchor": 31,                  // day due dates return to; kept by the hub
  "lead": null,                  // days of notice, 0–90; null = asset_recv_lead (default 7)
  "status": "active",            // active | paused | ended
  "notes": "",                   // 0–500, private
  "last_paid": "2026-12-15"      // latest payment date; kept by the hub
}
```

- At most 20 projects per node. Unknown fields are refused, and so is the old
  `recovery` field on `PUT /api/assets/{id}`. A panel loaded before the
  upgrade gets a 409 asking for a refresh, instead of its edit being stored
  or silently lost.
- **Expected recovery** is the sum, over **active** projects, of amount ÷
  months. Paused and ended projects expect nothing.
- **Removing a project keeps its payments.** Each payment carries the
  project's name, and the history shows 「项目已删除」. The editor suggests
  ending a project instead.
- **Stale writes:** `PUT /api/assets/{id}/recovery` sends the `version` it
  read. A confirmation, undo or edit elsewhere has raised it, so the save is
  refused (409) and cannot put back a due date that has since moved.

### 13.3 Due dates: month ends and leap years

`stepDue(due, months, anchor)` in TS and `recovery::step` in Rust use the same
rule: the next date falls in the month `months` later, on the anchor day, or
on that month's last day when the month is shorter.
- 01-31 → 02-28 → 03-31 → 04-30
- 2028-01-31 → 2028-02-29
- 2028-02-29 yearly → 2029-02-28 → 2032-02-29

This differs on purpose from the node's `addMonths`. A renewal date clamps
for good (01-31 → 02-28 → 03-28), as upstream renews. A collection returns
to its agreed day. The anchor is maintained by the hub:
- set from the first due date;
- kept when a new due date is that day, or a shorter month's last day;
- otherwise reset to the new date's day.

## 14. Payments (已收款)

### 14.1 Confirming

`POST /api/assets/{id}/recovery/{pid}/payments` takes:

```jsonc
{ "request": "req-9f…", "expect_due": "2027-01-31",
  "amount": 30, "currency": "CNY", "paid_on": "2027-01-30",
  "period_from": "2027-01-31", "period_to": "2027-02-28",
  "next_due": "2027-02-28", "note": "" }
```

The dialog proposes:
- the project's amount and currency;
- today as the payment date;
- one interval for the settled period;
- the next stepped date.

The administrator can change any of them, for example the amount actually
received, a different currency, or several periods paid at once.

Under the writer lock, in one transaction, the hub:
1. **Duplicate check:** if a payment with this `request` key exists, it returns
   that payment with `repeat: true` and records nothing. The dialog makes one
   key when it opens, so a double click, a retried request or a reload of the
   response all land here. The button also locks itself while a request is
   in flight.
2. **Stale check:** `expect_due` must equal the project's due date. A second
   tab still showing the old period gets 409 and settles nothing. In a burst
   of 10 concurrent confirmations with different keys, exactly one succeeded
   and nine got 409.
3. **Validation:**
   - The amount must be in cents and the currency three letters.
   - `paid_on` may be no later than tomorrow in the hub's zone.
   - The period must run forwards.
   - **`next_due` must be after the current due date.**
   - An ended project and one without a due date are refused.
4. **Record and advance:** the payment is stored with `due_before`,
   `anchor_before` and `due_after`, and the project's due date becomes
   `next_due`.

Nothing else ever moves a due date: no timer, no auto-renew, no overdue
cleanup.

### 14.2 Correcting and undoing

- **Correct** (`PUT /api/assets/{id}/payments/{pay}`) changes the amount,
  currency, date, settled period or note, and stamps `edited_at`. It never
  touches the due date.
- **Undo** (`DELETE /api/assets/{id}/payments/{pay}`) puts the due date and
  anchor back only when nothing moved them since: the payment must be the
  project's latest, and the due date must still be its `due_after`.
  Otherwise the hub answers 409 with the reason, and the panel offers
  「只删除记录」 (`?keep_due=true`), which removes the record and leaves the due
  date alone. Undoing twice finds nothing (404).
- **At most 1,000 payments per node, and nothing is ever dropped to stay
  under it.** At the limit, a confirmation is refused with 「这台节点的收款记录已达
  1000 条上限」: nothing is recorded, no older record is removed, and the due date
  does not move. A repeated request is still recognised. Correcting and undoing
  keep working, and removing a record makes room again. That would be a monthly
  project confirmed for 83 years. Tested in
  `a_full_history_refuses_new_payments_and_keeps_every_record`.

### 14.3 Three things kept apart

| | Source | Never confused with |
|---|---|---|
| Expected recurring recovery | active projects, normalised | money received |
| Outstanding | stored due dates before today, plus every later step before today | expected (it is past) |
| Received | payment records, as confirmed, in the currency received | expected (amounts and currencies can differ) |

## 15. Collection reminders

- **收款提醒 on 总览**, between 续费提醒 and the asset card:
  - Lists active projects due within their lead time, plus **every overdue
    one until it is confirmed or its date is edited**.
  - Each row shows the node, project, counterparty, amount, due date, days
    left or overdue, 「共 N 期未收」 when more than one period has passed,
    and an 已收款 button.
  - Projects without a due date are counted underneath as 需配置.
  - Hidden entirely on a hub with no projects.
- **Daily summary**, `recovery::digest`, called from the existing
  `housekeeping` pass right after the expiry digest:
  - Sent once a day from 09:00 **in the hub's time zone**, only when a
    notification channel is configured, and only when something is due.
    - The hub's zone is 设置 → 时区 (`timezone`). When that is unset, it is the
      system zone of the machine the hub runs on. The Docker image ships
      zoneinfo and sets `TZ=UTC`, so there it is UTC unless the compose file
      overrides `TZ`.
    - The startup log names the zone ("dates follow …"). The settings dialog
      shows it beside the summary switch.
    - The day the summary covers, "today", days left and days overdue are all
      counted in that zone. `asset_recv_sent` stores that zone's date.
    - Tested in `the_summary_follows_the_hub_time_zone`, with Asia/Shanghai
      against UTC.
  - **The panel** (收款提醒, the calendar, 逾期 flags) counts days from the
    **browser's** date, as the Phase 7 calendar does. When the browser and the
    hub are in different zones, they can differ by one day around midnight.
    Set 设置 → 时区 to your own zone to keep them aligned.
  - `asset_recv_sent` records the date, so restarts do not repeat it.
  - Uses the existing channels (`notify::send`): Telegram and webhook, with
    their templates and retries. Event `collection`.
  - Overdue entries come first; at most 20 lines, then 「……另外 N 项」.
  - Goes to the administrator's own channels only. Counterparties are never
    contacted. No credential was added.
    - The summary is one `notify::Note`, queued by `notify::send` and delivered
      by `notify::deliver` to exactly the channels configured under 通知
      (Telegram bot and chat, and/or webhook). No other address is read from
      projects or settings.
    - Its `node` field is empty. Names, nicknames and amounts are in the
      message text, as node names already are in the expiry digest.
    - Verified on 2026-12-07 with a real hub whose only channel was a local
      webhook receiver. It received exactly two POSTs after a restart past
      09:00 Asia/Shanghai: the existing expiry digest and one `collection`
      summary. A further restart sent nothing, and nothing else went
      outbound (automatic rates were off).
  - Switch: `asset_recv_notify` (default on). Default lead time:
    `asset_recv_lead` (0–90, default 7).

## 16. Cash-flow calendar (收支日历)

The Phase 7 renewal calendar now shows three kinds of entry, with a
全部 / 续费 / 收款 switch:

| Entry | Look | Action |
|---|---|---|
| Renewal, stored date | solid grey | 已续费 (the existing RenewDialog) |
| Renewal, projected | dashed | — |
| 到期不续 | dashed, struck through | — |
| Collection, stored due date | green outline | 已收款 |
| Collection, projected | dashed green | — (periods are settled in order) |
| Collection overdue (any date before today) | red outline | 已收款 on the stored one |
| Payment received | green fill, ✓ | — |

Four sums, in the base currency, each naming what it could not convert:
- 本月预计续费支出
- 本月预计收款, with 「其中 N 笔逾期」
- 本月已收款（实际）, from `GET /api/assets/payments?from=&to=` (at most 400 days)
- 逾期未收, as of today across all months

## 17. Migration, rollback and backups

**Migration** (`recovery::migrate`) runs at startup before the listener opens,
on every housekeeping pass, and when the asset list sees a legacy record:

- For each main record that still holds `recovery`, it appends a project to the
  node's book and rewrites the record without the field, in one transaction.
- The new project keeps the amount, currency and cycle. Its name comes from the
  old note (else 「回血」) and the note is kept in its notes. It is active if the
  recovery was enabled, otherwise paused.
- **Its due date is null (需配置)**, and no payment is created.
- A second run finds nothing to move. This was tested by restarting, and in
  `compat71.mjs`.

**Rollback to custom.3:**
- Main records parse unchanged.
- custom.3 shows no recovery, ignores the `asset:recv:` and `asset:pay:` rows,
  and never touches them.
- A recovery entered in custom.3 becomes one more project when this build runs
  again.
- Settings stay in place (`asset_base`, `asset_fx_*`, `asset_recv_*`).
- The collection digest stops while rolled back, and nothing else changes.

**Rollback to official v1.6.0:** the fork rows are ignored, as with custom.3.

**Backups:** the new rows are part of the file.
- A custom.3 backup restored here migrates on start, or on the first list
  after a live restore.
- A backup taken here restores into custom.3 and comes back intact.

**Node deletion** removes all three rows. Orphans left by an older build are
swept.

## 18. Measurements (Phase 7.1)

On the 500-node Phase 7 worst-case database, with this build in release mode:

| Case | `GET /api/assets` | `GET /api/assets/payments` (1 month) | One node's book |
|---|---|---|---|
| 2 projects and 24 payments per node | 0.10–0.17 s, 700 kB | 33 ms, 95 kB | 1 ms, 8.6 kB |
| Every limit: 20 projects × 200 payments, all text at its maximum | 0.37–0.52 s, 4.8 MB | 0.69–0.89 s, 1.8 MB (a year queried) | 4 ms, 244 kB |

- Migrating 500 legacy records took under 0.7 s at startup, including startup
  itself.
- The 500-node Phase 7 main records are the same worst case as §4, which
  dominates the first row.
