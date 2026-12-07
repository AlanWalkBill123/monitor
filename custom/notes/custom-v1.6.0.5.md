Fifth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds resource analysis (资源分析) and fixes two issues found in custom.4.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–4. No migration runs.
- The public status page, its node charts, themes and the public node list are not modified.
- The official Linux agent and the bundled Windows agent ([`custom-v1.3.0.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.1)) are unchanged. Neither reports more often or with more permissions.

## New in this release

- **资源分析 (`/admin/analysis`, admin only).** Statistics over the history the hub already keeps. Nothing new is collected or stored.
  - **Ranges:** 24 hours, 7, 30 (default) and 90 days, within the retention you have set.
  - **Summary:** nodes with enough data, low-utilisation candidates, nodes under resource pressure, nodes with too little data, and the monthly net expense of renewal-review candidates in your base currency.
  - **Comparison table:** CPU and memory average and P95, the recorded CPU peak, disk use and growth, average and peak network throughput, data coverage, and monthly net expense. Filter by group, purpose, importance, verdict or data availability, and sort.
  - **Per-node detail:**
    - CPU, memory, disk and network figures, with estimated headroom;
    - the actual observation period and resolution;
    - cost, expected recovery and net expense;
    - the reasons for the verdict;
    - a weekday × hour heatmap of CPU, memory or network in the hub's time zone;
    - a link to the node's existing history charts.
  - **Honest figures:**
    - P95 is named for what it is: the P95 of minute means (24 hours) or of hourly means (longer ranges), never an instantaneous value.
    - Peaks are the agent's recorded single-report peaks.
    - Coverage is measured against the whole requested window, and offline or missing time is never counted as 0.
    - Transfer volume is an estimate over the observed time and is separate from billing traffic. No bandwidth percentage is invented.
- **Verdicts are transparent rules with editable thresholds:** 数据不足 / 资源偏紧 / 低利用率候选 / 资源余量充足 / 正常, each with its reasons.
  - Low CPU alone never makes a node idle. Memory and network must be low too.
  - Forwarding nodes with real traffic are explained, not flagged.
  - Important, standby, free, cost-covered and 到期不续 nodes, nodes currently offline, and any you exclude, are never proposed for renewal review. Unclassified nodes are marked for human review.
  - A recorded CPU burst far above the hourly P95 is named in the explanation.
  - Savings show the gross cost, the recovery that would be lost, and the net. Savings from 到期不续 nodes are not counted twice.
  - Everything is advisory, and nothing is changed automatically.

## Fixes (found in custom.4)

- **Currency and exchange rate settings** is now a recognisable button with an icon in the 资产管理 header. It shows the base currency and an amber dot while a rate is missing or stale.
- **Confirmed free nodes no longer show 未填成本.**
  - A 「确认免费（0 成本）」 checkbox now sits beside the price on the node's 计费 tab, and typing `0` there ticks it.
  - Rows showing 未填成本 get a one-click 「确认免费」.
  - Confirmed free nodes show ¥0.00 · 免费, count as configured, need no rate and no billing interval, and have no cancellation savings.
  - **Existing nodes priced 0 are not reclassified automatically.** Confirm the ones that really are free.
  - Expiry and renewal behaviour are unchanged.

## Data and privacy

- New data is one `setting` row, `analysis_config`: thresholds and excluded nodes.
- The analysis routes (`/api/analysis*`) are admin-only. They read history on the hub's read-only connection, at most two at a time.
- No public endpoint gains a field.

## Upgrade

- **From `v1.6.0-custom.4`:**
  1. Back up.
  2. Change the image tag to `v1.6.0-custom.5`, then run `docker compose pull && docker compose up -d`.
  3. Reload open panel tabs.
- For a 90-day analysis, set 数据 → 历史保留 to 90 days or more. History starts accumulating from then.
- **From earlier versions:** see `custom/DEPLOYMENT.md`.

## Rollback

- Put the previous image tag back. No restore is needed.
- custom.4 ignores `analysis_config`, and keeps every 免费 confirmation made here (the same flag).

Tested on disposable databases with the released custom-v1.6.0.4 and official v1.6.0 binaries: upgrade, rollback and return, and backups in both directions.

## Measured

| Measure | Value |
|---|---|
| Hub binary in the image | amd64 +74 kB (+0.84%), arm64 +61 kB (+0.79%) |
| Panel JavaScript | +10.4 kB gzipped |
| 资源分析, 500 nodes, 90 days (1.08 M hourly rows) | about 1.0 s; 30 days 0.4 s; one node with heatmap ≤ 5 ms |
| Writes to the database during continuous analysis | median unchanged (0.8 ms), worst 60 ms |
| Peak memory during the 500-node runs | 76 MB |

## Known limitations

- Hourly P95s smooth spikes shorter than an hour. The recorded peak shows that they happened.
- The agents report no memory peak and no disk I/O, so neither is shown.
- Capacity history is not stored. A resize is detected only when a reading exceeds today's capacity.
- A 90-day analysis needs a 90-day retention.
- Heatmaps built from hourly rows in half-hour time zones are approximate, and marked so.
