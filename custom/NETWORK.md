# Network analysis (Phase 9)

Status: implemented on `feat/network-analysis`, waiting for review.
Proposed release: `custom-v1.6.0.6` / `v1.6.0-custom.6`.

网络分析 (`/admin/network`, admin only) draws conclusions from the TCP probe
results the hub already stores, one probe target at a time. No latency
timeline is drawn here. Each node links to its status page (`/node/{id}`),
whose latency chart is unchanged, and to the probe settings (`/admin/ping`).

## 1. What a probe result is [read from the code]

| Step | Behaviour (agent `tcp_ping`, hub `agent_ws`) |
|---|---|
| Schedule | Each probe (`ping_task`: name, `target` = `host:port`, `interval` 5–3600 s) runs on every node assigned to it (`ping_node`). There is one round per interval, and missed ticks are delayed, never fired back to back |
| Resolution | `lookup_host(target)` with a 900 ms deadline. An overrun produces **no result at all**; a resolver error produces −1 |
| Connect | The first of up to 3 resolved addresses that completes a TCP handshake within **900 ms**. The value is the handshake time in ms, **resolution not included**. If none completes, the value is −1 |
| Address family | Whichever address answered; the agent reports no family. Only a literal IPv4 or `[IPv6]` target fixes it. A name can resolve differently per node and per round |
| Report | `ping.result {task_id, latency_ms}`, stamped with the hub's arrival second and held until the next minute frame. Bursts are de-duplicated per second |
| Minute tier | `ping_record(node_id, ts, task_id, latency)`: **every result**, kept `min(retention, 7)` days |
| Hourly tier | `ping_hour(node_id, task_id, ts, answered, lost, latency, lo, hi)`: per hour, **exact counts**, the **median** of the answers, their min and max. No mean and no other percentile |
| Not stored | which address answered, DNS time, the reason for a −1 (refused, timeout or DNS), assignment history, and target or interval history |

## 2. What is calculated, and how

**One resolution per range**, the same for every node of a target:

| Range | Read from | Exact | Approximate | Unavailable |
|---|---|---|---|---|
| 24 h, 7 d (default) | single results | min, **P50** (middle two averaged), **mean**, **P95** (nearest rank), max, spread (P95 − P50), failures and attempts | — | — |
| 30 d, 90 d | hours | min (min of `lo`), max (max of `hi`), failures and attempts | **P50** = answer-weighted median of hourly medians (shown with ≈) | single-connection P95, mean, spread. Shown instead: the **P95 of the hourly medians**, labelled 「小时中位数 P95」: how much the typical latency moved from hour to hour, never a connection percentile |

- **Failures are never in a latency percentile.** −1 rounds are excluded from
  P50 and P95.
- **Failure rate = recorded failures ÷ recorded attempts.** This holds at both
  resolutions, because hours keep `answered` and `lost` exactly. It is called
  **TCP 连接失败**: no handshake within 900 ms, or no resolution. It is never
  called packet loss.
- **Attempts are what was recorded.** Missing rounds are not successes,
  failures or zero latency. The page separates:
  - **expected** = time in window ÷ interval;
  - **coverage** = recorded ÷ expected;
  - **node online** = minutes with a metric row;
  - **missing while online** = rounds the interval implies during online time
    with no result: a resolver overrun, an assignment change, or a lost frame.
    It is disclosed when above 20%.
- **Disabled probes:** only current assignments are analysed. Past
  unassignment is not recorded, so its gaps read as missing rounds.
- **Spread:** P95 − P50 of single results, labelled 「波动」. It is not jitter: no
  per-packet timing exists.

### 2.1 Target identity and changes

- A target is a probe (`ping_task.id`): its `host:port`, TCP, and the family
  its target string fixes (IPv4, IPv6, or 「域名」 with the per-node resolution
  caveat). Different probes are never compared, and nothing is ranked across
  targets.
- **Changes:** this build records every save that changes a probe's target or
  interval in `network_probe_log` (a `setting` row; at most 20 entries per
  probe).
  - Results before the latest change belong to a different measurement and
    are excluded.
  - A comparison window that straddles the change is unavailable.
  - An edit made by a build that keeps no log (custom.5, during a rollback) is
    **detected**: the current target no longer matches the last entry. It is
    logged at the moment it is noticed, results before that are excluded, and
    the page says so.
  - Edits made before this build cannot be traced, and the page says that
    too: the historical data cannot be confirmed to come from one target and
    interval.
- **Assignment changes are never recorded**, before or after this build. An
  unassigned stretch reads as missing rounds, not failures, and the page says
  so.

## 3. Peak hours

- **Window:** whole hours in the hub's zone (设置 → 时区), `[start, end)`,
  default **19:00–23:00**. A start after the end crosses midnight, for example
  22–2. Configurable under 高峰与阈值 (`network_config`).
- **Single results** are assigned by their own local hour, exactly. Each
  result's offset is taken at its own time, so DST moves results into the right
  local hour (tested with America/New_York).
- **Hourly rows** are UTC hours and are assigned by their start. In a
  half-hour zone each row straddles two local hours; the split is then marked
  approximate on the page.
- **Comparison:** peak and off-peak each get their own P50, P95, spread, max,
  failure rate, attempts and coverage, with the absolute ms and relative %
  change.
- **Degradation is flagged only when both periods hold enough attempts** (≥ 30
  each by default) **and** any of these holds:
  - P50 rises by ≥ **15 ms** and ≥ **20%**, so a 2 → 8 ms rise is not +300%
    "degradation";
  - **P95 rises by the same rule while P50 stays put** (tail degradation;
    single results only);
  - the failure rate rises by ≥ **2** points with ≥ 5 peak failures.

  Wording: 「观察到高峰时段劣化…不能据此认定运营商拥塞或线路问题」.

## 4. Period comparison

- The window is compared with the one immediately before it, of equal length,
  in the same zone and for the same target, at **one resolution for both**:
  - single results for 24 h vs the previous 24 h (both within the raw week);
  - hours for 7, 30 and 90 days (the previous week is no longer raw).
- **Unavailable** when the earlier window is beyond retention (7 d needs 14 days
  of hours; 30 d needs 60), or when a target change falls inside the two
  windows.
- Peak-hour figures are compared too (本期高峰 / 上一期高峰), along with each
  period's attempts and coverage, so an incomplete period is visible.
- "Decline" uses the degradation thresholds above, on P50, on P95 (the
  hourly-median P95 from hours, labelled as such) or on the failure rate, and
  needs enough attempts in both periods.
- Without a recorded series start, the reason adds that pre-release target,
  interval or assignment changes cannot be ruled out, so the periods may not
  be fully comparable. The comparison section says the same. Wording: 「仅为统计变化，不能据此推断线路变更、商家故障或攻击」.

## 5. Indicators (`web-admin/src/lib/network.ts`, all thresholds editable)

The indicators are independent, so a node can carry several.

| Indicator | Rule (defaults) |
|---|---|
| 数据不足 | fewer than **100** attempts, or coverage below **60%** |
| 连接失败较多 | failure rate ≥ **2%** and at least **5** failures |
| 延迟波动较大 | Either rule: **intermittent spikes**, where ≥ **1%** of answers (and at least 5) are ≥ P50 + max(**50 ms**, P50); this catches spikes too rare to move the P95. Or spread ≥ **20 ms** and ≥ **50%** of P50; from hours, hourly-median P95 − P50 by the same rule. When peak degradation is found, both are judged on off-peak, so the evening rise is not counted twice, and spikes outside the peak still show |
| 晚高峰劣化 | §3 |
| 近期质量下降 | §4 |
| 表现稳定 | enough data, none of the above, single-result evidence, **and fewer than 10% of the rounds owed while the node was online missing**. With more missing (for example, DNS overrunning 900 ms), the result is 「未见异常（证据有限）」 with that reason. Offline time is disclosed separately and is not counted as missing |
| 未见异常（证据有限） | the same, from hourly summaries only: no connection P95 exists |

- A distant node with a high but steady latency is never "unstable". Spread is
  judged against both an absolute and a relative threshold.
- **Shared observation, with real temporal overlap:**
  - Each node reports the local dates on which its own peak P50 exceeded its
    off-peak P50 by both thresholds (`peak_days`, at least 10 rounds in each
    period of the day), and the dates of this window whose P50 exceeded the
    previous window's (`decline_days`).
  - The page names a shared observation only when ≥ **3** flagged nodes were
    degraded on the **same dates**: at least two common dates, or one for a
    24-hour range. Nodes flagged on different days are not grouped.
  - The wording names the dates and says it is a coincidence in time that
    proves no cause, nor that the target or a provider is at fault.
- Each indicator explains itself in the node's details.
- **Asset context:**
  - monthly cost, expected recovery, net (Phase 7.1 rates, confirmed-free
    handling, incomplete-rate rules);
  - purpose, intention and importance;
  - a purpose filter, for comparing nodes that serve the same role.

  There is no latency-per-currency ratio and no value score. Nothing proposes
  cancellation, and nothing changes probes, routes or intentions.

## 6. API, bounds and security

| Route | Notes |
|---|---|
| `GET /api/network/targets` | `Admin`: probes, their assignments, family and change log, and the settings |
| `GET /api/network?task=&range=` | `Admin`: every assigned node. 400 for any other range or no task; 404 for an unknown task |
| `GET /api/network/{node}?task=&range=` | `Admin`: one node plus its heatmap (median / spread / failure rate per weekday × hour, with attempts). 404 if not assigned |
| `PUT /api/network/config` | `Admin` + same-origin. Bounded; peak start ≠ end |

- **Concurrency:** these share **Phase 8's gate** (`analysis::GATE`): 2 analysis
  requests at once across both pages; the rest get 503 「分析请求太多，稍后再试」.
  The page shows the reason with 重试 and keeps the range and target selectors.
- **Reads:** on the read-only connection, per node by the key
  `(node_id, ts, task_id)`, off the runtime. One node and probe is held at a
  time: up to 10,080 results for 7 days at a 60 s interval.
- **Read-only:** analysis never creates, changes or enables a probe, and takes
  no destination as a parameter (only an existing probe id).
- **Public isolation:** the router test checks that public and admin
  `/api/nodes` and `/api/settings` carry no analysis key.

## 7. Measured (2026-12-07, release build, this workstation)

| Database | Size |
|---|---|
| Nodes, probes and assignments | 500 nodes, 3 probes, every node assigned to each: **1,500 node-target pairs** at a 60 s interval |
| Single results (7 days) | **15.12 M** rows |
| Hourly rows (90 days) | **3.24 M** rows |
| Metric history (Phase 8 dataset) | 5.04 M minute rows and 1.08 M hourly rows |
| File | 755 MB |

| Request | Time | Size |
|---|---|---|
| Cross-node, one target, 24 h | 1.5 s | 1.1 MB |
| … 7 d (raw window plus hourly comparison over 14 d) | 3.4 s | 1.1 MB |
| … 30 d / 90 d | 2.1 s / 2.3 s | 1.1 / 1.0 MB |
| One node: stats, comparison and heatmap (24 h / 7 d / 30 d / 90 d) | 5.0 / 9.9 / 6.1 / 6.5 ms median | — |
| 6 concurrent 7-day requests | 2 served (slowest 6.4 s), 4 refused with 503 | — |
| A settings write, idle / during continuous double analysis | 0.7 / 0.8 ms median, 48 ms max over 9,460 writes | — |
| Agent ingestion during 152 s of continuous double analysis | 5 live agents: 30 probe results and 15 minute rows stored, as their schedule implies | — |

- Peak RSS: 148 MB across the run, 30 MB idle.
- On the 13-node synthetic hub of the screenshots: 26–55 ms per cross-node
  request.

**Assessment:** realistic fleets (tens of nodes) answer in well under a second.
The 500-node case takes seconds but is bounded by the gate and does not slow
the writer. No caching was added.

## 8. Limitations

- Hourly history (30 and 90 days) has no connection P95 or mean, so P50 there
  is approximate.
- The address family of a name target is unknown, and a name may reach
  different servers per node.
- The reason for a −1 is not recorded: refused, timeout and DNS failure look
  the same.
- Probe assignment history is not recorded, so an unassigned period reads as
  missing rounds.
- Target and interval edits made before this build cannot be traced.
- Heatmaps under 4 weeks are marked as too thin to show a weekly pattern.
- Heatmap scales (Phase 10):
  - failure rate is a fixed 0–10% scale, with 10% and above darkest;
  - median and spread stay relative to the node and are labelled so;
  - the palettes are shared with 资源分析 (`custom/INSPECT.md`).
- Results reusable by Phase 10 (reports and notifications) are the per-node
  slices of `network::analyse` and the indicators of `lib/network.ts`. Neither
  is wired to notifications in this phase.

## 9. Final checks before release (2026-12-07)

| Check | Result |
|---|---|
| Tail degradation with a steady P50 | **Fixed.** Peak and decline now also compare P95. Rare spikes (under 5%, invisible to the P95) are counted per slice and raise 延迟波动较大. A peak flag no longer hides off-peak spikes |
| Missing rounds and DNS overruns | **Fixed.** 表现稳定 now requires fewer than 10% of online rounds to be missing; otherwise 「未见异常（证据有限）」 with the reason. Coverage, online time, missing-while-online and the failure rate stay separate figures |
| Unknown pre-release identity | **Fixed (disclosure).** The target line, the comparison section and the decline reason all say when pre-release target, interval or assignment changes cannot be ruled out |
| Shared observation needs overlap | **Fixed.** It requires common local dates (above) and names them |
| Admin-only | **Verified.** All 9 analysis routes (network and resource) answer 401 to anonymous callers and to an invalid session, on a running hub and in the router tests |
