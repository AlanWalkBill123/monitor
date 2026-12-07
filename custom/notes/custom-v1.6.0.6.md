Sixth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds network analysis (网络分析).

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–5. No migration runs.
- The public status page, its latency charts, themes and the public node list are not modified.
- The official Linux agent and the bundled Windows agent ([`custom-v1.3.0.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.1)) are unchanged. Probes run exactly as before: same targets, intervals and traffic.

## New in this release

- **网络分析 (`/admin/network`, admin only).** Statistics over the TCP probe results the hub already keeps, one probe target at a time. Only nodes probing the same target are compared, and there is no ranking across targets.
  - **Ranges:** 24 hours, 7 days (default), 30 and 90 days.
  - **Filters:** group, purpose, address family, indicator, data availability, and all day, peak or off-peak.
  - **Per node:**
    - P50, P95, min and max, spread (P95 − P50);
    - TCP connection failures over attempts;
    - coverage against the probe's interval, and online time;
    - change in peak-hour P50;
    - monthly cost and net expense.
  - **Details:** a peak versus off-peak table, a comparison with the previous period of equal length, a weekday × hour heatmap (typical latency, spread, failure rate), asset context, and links to the node's latency chart and to the probe settings.
- **Honest statistics:**
  - **7 days and shorter use every single result**, so P50, mean and P95 are exact.
  - **30 and 90 days use the hourly summaries.** Failures, minimum and maximum stay exact, the P50 there is an approximation (marked ≈), and connection P95 and mean are unavailable.
  - Failures are never part of latency percentiles. TCP connection failures are not called packet loss.
  - Missing rounds count neither as successes nor as failures.
- **Indicators are rule-based with editable thresholds:** 表现稳定, 延迟波动较大, 连接失败较多, 晚高峰劣化, 近期质量下降, 数据不足.
  - A distant but steady node is not "unstable". Intermittent spikes too rare to move the P95 are counted and reported.
  - A P95 rise counts as degradation even when the P50 stays put.
  - "Stable" also requires that few rounds went missing while the node was online.
  - Peak-hour degradation needs both an absolute (15 ms) and a relative (20%) rise, and enough samples in both periods.
  - "Stable" needs single-result evidence; hourly summaries alone say 「未见异常（证据有限）」.
  - When several nodes degrade toward the same target on the same dates, the page names those dates without blaming the target or a provider.
- **Peak window:** set in the hub's time zone. It defaults to 19:00–23:00 and may cross midnight.
- **Probe target or interval changes** are recorded from now on. Results from before a change are not mixed with the new series.

## Data and privacy

- New `setting` rows: `network_config` and `network_probe_log`.
- Analysis routes (`/api/network*`) are admin-only and read-only towards probes. They share the 资源分析 limit of two requests at a time.
- No public endpoint gains a field.

## Upgrade

- **From `v1.6.0-custom.5`:**
  1. Back up.
  2. Change the image tag to `v1.6.0-custom.6`, then run `docker compose pull && docker compose up -d`.
  3. Reload open panel tabs.
- **From earlier versions:** see `custom/DEPLOYMENT.md`.

## Rollback

- Put `v1.6.0-custom.5` back. No restore is needed; custom.5 ignores the new rows.
- A probe edited while rolled back is detected when custom.6 returns.

Tested on disposable databases with the released custom-v1.6.0.5 and official v1.6.0 binaries: upgrade, rollback and return, and backups in both directions.

## Measured

| Measure | Value |
|---|---|
| Hub binary in the image | amd64 +106 kB (+1.21%), arm64 +74 kB (+0.95%) |
| Panel JavaScript | +8.8 kB gzipped |
| 网络分析, 500 nodes × 3 targets (15.1 M results, 3.2 M hourly rows) | 1.5–3.4 s per target; one node with heatmap ≤ 10 ms |
| Database writes during continuous analysis | median unchanged, worst 48 ms |

## Known limitations

- The agent does not report which address answered, so a domain target's address family is unknown and nodes may reach different servers.
- A failed round's cause (refused, timeout or DNS) is not recorded.
- Probe assignment history and pre-release target edits cannot be traced.
- Hourly summaries have no connection P95 or mean.
