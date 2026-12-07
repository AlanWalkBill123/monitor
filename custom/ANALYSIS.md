# Resource analysis (Phase 8)

Status: implemented on `feat/resource-analysis`, waiting for review.
Proposed release: `custom-v1.6.0.5` / `v1.6.0-custom.5`.

资源分析 (`/admin/analysis`, admin only) is a decision-support page. It draws
conclusions from the history the hub already stores. It draws no time series:
each node links to its existing status page (`/node/{id}`), whose CPU, memory,
disk and network charts are unchanged.

## 1. The history the hub keeps [read from the code]

| Tier | Table | Kept | One row is | Peaks |
|---|---|---|---|---|
| Minute | `metric` | `min(retention, DETAIL_DAYS = 7)` days | the minute's reports: CPU, memory, disk and counts as **means**; network as the **rate over the interval since the previous row**, from the kernel byte counters | `cpu_max`, `net_rx_max`, `net_tx_max`: the highest single report in the minute, as the agent measured it over one report interval |
| Hour | `metric_hour` | `retention_days` (1–365, default 30) | the minute rows of the hour: means, with `minutes` = how many | the max of `MAX(mean, peak)` of its minutes |
| Capacity | `node.cpu_cores`, `mem_total`, `disk_total` | current value only | — | — |
| Billing traffic | `traffic` | per period, reboot-safe | counters by boot epoch | — |

Metric meanings (agent source):
- **CPU:** busy percent of the whole machine, 0–100. It is not per core.
- **Memory used:** `MemTotal − MemAvailable` on Linux, like the used column of
  `free`. Reclaimable cache and buffers are not counted as used. The agent
  sends no memory peak.
- **Disk:** capacity in use, not I/O.
- **Network:** each row stores a rate. Within one boot epoch the hub derives it
  from the counter delta, so a counter reset after a reboot starts a new mark
  and is never read as a negative or huge value. Time without rows (offline,
  hub down) has no rate at all.

Folding (`Db::roll_up`) moves a watermark (`history_rolled`) hour by hour.
Before the watermark an hour is a `metric_hour` row. After it, the minute rows
are still the only copy. The charts read both sides, and so does the analysis
(`Db::analysis_rows`).

## 2. What the analysis computes, and how

**One resolution per request**, the same for every node, so nodes compare like
with like:

| Range | Resolution | P95 is |
|---|---|---|
| 24 h | minute rows | **P95 of minute means** (分钟均值 P95) |
| 7, 30, 90 days | hours: `metric_hour` before the watermark, the minute rows after it grouped by hour | **P95 of hourly means** (小时均值 P95), weighting each hour by the minutes it holds |

- **Average:** weighted by minutes, so it equals the mean of every minute row
  behind it.
- **P95:** a weighted percentile over the units above. It is computed from the
  units every time and never from stored or averaged percentiles. It is never
  presented as an instantaneous P95.
- **Peak:**
  - CPU and network use the stored peaks: the highest single report, a real
    peak, which can be far above any mean (a 15 s spike to 100% is a minute at
    25%).
  - Memory has no recorded peak. The page shows the highest mean of a unit and
    says so: 「最高（小时均值，无瞬时峰值）」.
- **Coverage:** minutes with a row ÷ **minutes in the requested window**. A node
  with 5 days of history in a 30-day window shows 17%, never "complete". The
  real observation period (first and last row), the resolution, and when the
  node was added are shown beside it.
- **Coverage is counted, not estimated.**
  - Each minute row stands for one observed minute.
  - Each hourly row carries `minutes`, the number of minute rows folded into
    it, so a sparse hour with 5 rows counts 5 minutes, never 60.
  - The only deviations are small:
    - a minute holding just one report still counts as a minute;
    - an agent run with `--interval` above 60 s writes fewer than one row a
      minute, and is *under*-counted.

    Neither makes coverage look higher than the time actually observed.
- **Missing is not zero.** Offline time, gaps and a hub that was down simply
  have no rows. Nothing is filled in.
- **Disk growth:** the least-squares slope of disk in use over the window,
  bytes per day, computed only when the rows span at least 2 days. Remaining
  space is current capacity minus the latest row. The projected days to full
  follow from the slope.
- **Network:**
  - **Throughput:** average and peak rates, received and sent.
  - **Observed transfer:** Σ rate × minutes over the rows, so only the
    observed time. It is labelled an estimate, and is not the billing-period
    traffic: that lives in `traffic` and on the node page, and is unchanged.
  - **No bandwidth percentage is shown.** Capacity is unknown, and observed
    throughput says nothing about it.
- **Capacity changes:** a row above the node's *current* `mem_total` or
  `disk_total` (+2%) means the machine was resized. Memory percentages for the
  window are then not judged, and the page says so. Capacity history is not
  stored, so a resize *down* without a reading above the new size goes
  undetected.
- **Headroom:**
  - CPU: `cores × (100 − P95)%`.
  - Memory: `mem_total × (1 − P95)`.
  - Disk: capacity left.

  These are labelled observational estimates, not safely allocatable capacity.

### 2.1 Heatmap: weekday × hour

- Cells are local weekday and hour in the **hub's zone**: 设置 → 时区, else the
  host's. Each row's offset is taken at its own timestamp, so a DST change
  moves it to the right local hour.
- Each cell holds the minute-weighted mean of the units that start in that
  hour, and the minutes behind it.
- **Empty cells are dashed, never zero.** Cells with under half the minutes a
  full window would hold are marked 样本少. Ranges under 4 weeks carry a note
  that one or two observations per cell show no pattern.
- **Half-hour zones:** hourly rows are UTC hours, so in a zone like
  Asia/Kolkata each hourly row is counted in the local hour it starts in, and
  the map is marked approximate. Minute rows are exact.
- **Scale:**
  - CPU and memory: a fixed 0–100% scale.
  - Network: the node's own busiest cell. It shows throughput (bytes/s),
    labelled as relative to that node, never as a share of bandwidth.
- **Colours (Phase 10):** four palettes shared with 网络分析 and kept per
  browser. The default is green → yellow → orange → red; the original blue
  is still offered. Each legend says 固定刻度 or 相对刻度. See
  `custom/INSPECT.md`.
- **Colour:** one-hue sequential blue in 6 bins, with separate light and dark
  steps.

## 3. Assessment rules (`web-admin/src/lib/analysis.ts`)

Settings live in `analysis_config`, edited under 评估设置. The setting is not
part of the settings API.

| Verdict | Rule (default thresholds) |
|---|---|
| **数据不足** | coverage < **70%** of the window, or no rows. Never judged idle. Pressure found anyway is still listed |
| **资源偏紧** | any of: CPU P95 ≥ **80%**; memory P95 ≥ **85%**; disk in use ≥ **90%**; disk full within **30 days** at the observed growth |
| **低利用率候选** | **all** of: CPU P95 < **10%**; CPU average < **5%**; memory P95 < **40%**; network average (received + sent) < **10 KB/s**; memory judged (no resize). A missing network figure is not zero, so no verdict is reached |
| **资源余量充足** | CPU P95 < **40%** and memory P95 < **60%** |
| **正常** | otherwise |

Low CPU alone is never enough. A node with low CPU but real traffic is never
low; it is explained instead: 「CPU P95 较低，但网络活动较高…可能是正常的中转或代理节点」.
Forwarding purposes (中转机, 线路机, 落地机, 共享转发) are named in that
explanation.

**Renewal review (续费评估候选)** is a low-utilisation node with nothing
protecting it. Each protection is stated in the node's reasons:

| Protection | Reason shown |
|---|---|
| 重要节点 | 重要基础设施，仅提供资源余量参考 |
| purpose 备用资源 | 备用节点，可能有意闲置 |
| excluded under 评估设置 | 已设置为不参与续费评估 |
| intent 到期不续 | its saving is already in 资产管理's 潜在节省 and **not counted twice** |
| confirmed free | no direct saving; can be repurposed |
| recovery covers the cost, or a profit | not financial waste |
| cost unknown or unreadable cycle | no saving invented; complete the billing first |

Two more protections:
- **A node offline right now** is never proposed, even with enough history:
  「当前离线：先确认节点状态，离线不代表闲置」.
- **A recorded CPU peak** at or above the pressure threshold, and 30 points or
  more above the P95, is named in the reasons whatever the verdict: 「记录到 CPU
  峰值 97%（单次上报），远高于 P95…存在短时高负载」. This covers short jobs that
  hourly means smooth away.

"续费评估" is a list for a person to review. Nothing on the page proposes
cancellation, and nothing is changed.

The remaining cases are proposed for review, with notes:
- 未分类 asks for a human decision on the purpose.
- A partial recovery says how much income would be lost.

**Savings (monthly, base currency):** gross cost − expected recovery lost =
net. All of it comes from `economics()` in `lib/assets.ts`, with the Phase 7.1
rates. A figure needing a missing rate makes the node's savings incomplete. It
is then left out of the total and counted separately, and is never converted
1:1.

Nothing here changes a node, its purpose, importance, billing, intention or
services.

## 4. API, bounds and security

| Route | Notes |
|---|---|
| `GET /api/analysis?range=24h\|7d\|30d\|90d` | `Admin`; every node's statistics. Any other range is 400. At most **2** at once (the rest 503). Off the runtime (`spawn_blocking`), on the read-only connection, one snapshot per node |
| `GET /api/analysis/{id}?range=` | the same for one node, plus its heatmap and the zone |
| `GET/PUT /api/analysis/config` | `Admin` + the router's same-origin check; values bounded, low thresholds below tight ones, unknown fields refused |

- Reads seek by the key `(node_id, ts)`, one node at a time, releasing the
  reader between nodes so charts interleave. Memory is bounded by one node's
  window: at most 2,160 hourly units or 1,440 minutes.
- Nothing is stored or copied, and nothing new is collected. Agents and their
  report rate are unchanged. No external service is used.
- Public endpoints are unchanged. The router test checks `/api/nodes` (public
  and admin) and `/api/settings` for any analysis key.

**Refused requests:** past the limit of 2, the hub answers 503
「分析请求太多，稍后再试」. The page shows that message with a 重试 button and
keeps the range switcher. If earlier results are on screen, they stay and are
marked as the previous range's. A failed heatmap has its own 重试.

## 5. Measured (2026-12-07, release build, this workstation)

500 nodes, 90 days of hourly rows (1.08 M) and 7 days of minute rows (5.04 M),
a 403 MB file, 5 real agents reporting each second throughout:

| Request | Time | Size |
|---|---|---|
| list, 24 h (minute rows, 720 k) | 0.64 s | 270 kB |
| list, 7 d | 0.20 s | 269 kB |
| list, 30 d | 0.40 s | 270 kB |
| list, 90 d | 0.99 s | 280 kB |
| one node + heatmap, 24 h / 7 d / 30 d / 90 d | 4.3 / 2.3 / 3.4 / 5.0 ms (median) | — |
| 6 concurrent 90-day lists | 2 served (slowest 2.0 s), 4 refused with 503 | — |
| a settings write, idle / during continuous double 90-day analysis | 0.9 ms / 0.8 ms median, 60 ms max over 6,897 writes | — |

- Peak RSS: 76 MB across the whole run, 25 MB idle.
- On the 13-node synthetic hub used for the screenshots, the 90-day list takes
  29 ms.
- The binary and bundle sizes are in the release notes.

## 6. Known limitations

- Hourly P95s smooth out spikes shorter than an hour. The recorded peak shows
  them, but it is a single maximum, not a distribution.
- No memory peaks or disk I/O figures exist in the history, so none are shown.
- Capacity history is not kept, so a resize is detected only when a reading
  exceeds today's capacity.
- A 90-day range needs a retention of at least 90 days (数据 → 保留). With 30,
  the page says only 30 days exist, and coverage stays measured against 90.
- The 24-hour range reads minute rows, which exist only for the last 7 days
  (or less with a shorter retention).
- Heatmaps in half-hour zones from hourly rows are approximate (marked).
- 当前离线 comes from the live connection map at the time of the request.

## 7. Phase 7.1 fixes in this release

**A. Currency and rate settings button.** The link at the end of the rate line
is now a button in a new header row of 资产管理:
- outlined, with a settings icon, the label 「币种与汇率 · CNY」, and hover and
  focus rings;
- an amber dot while a rate is missing or stale.

The rate line remains as information. The rate logic is unchanged.

**B. Confirmed free nodes.**
- **Cause:** upstream stores `price REAL NOT NULL DEFAULT 0`. Typing `0` and
  leaving the price blank store the same value, and the editor redisplays 0 as
  an empty field with the placeholder 免费. The asset record's `free` flag
  (Phase 7) was the only signal, and its only control sat on the 资产 tab.
  Setting 0 on 计费 never set it.
- **Fix, with no schema change:**
  - **On 计费:** a 「确认免费（0 成本）」 checkbox beside the price, bound to the
    same flag. Typing `0` in this editor ticks it, and typing a price above 0
    clears it. Typing `0` and then clearing the field undoes the tick it
    caused; a box ticked by hand is left alone. Opening a node never changes
    it, so **a legacy 0 stays 未填成本 until confirmed**. A node switched to a
    price above 0 is recurring whatever the flag says, and the editor clears
    the flag. All of this was verified in the browser on 2026-12-07.
  - **In the asset table:** a 「确认免费」 action on each 未填成本 row.
- **States:**
  - confirmed free → ¥0.00 · 免费: configured, counted as 0, zero savings, and
    no rate needed;
  - price 0 unconfirmed → 未填成本;
  - unreadable cycle → 周期无法识别;
  - one-off → 一次性;
  - otherwise recurring.

  A confirmed free node needs no recurring interval.
- **Behaviour is the same across** the asset dashboard, list and editor, 总览,
  and 资源分析. Expiry and renewal are untouched.
- **Also fixed:** a free node priced in a currency without a rate was left out
  of the totals as 缺汇率. Zero now needs no rate. This was found by the new
  regression test.
