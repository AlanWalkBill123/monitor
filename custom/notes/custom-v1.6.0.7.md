Seventh enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds automated inspection (巡检报告) and heatmap colour palettes.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–6. No migration runs.
- The public status page, its charts, themes and the public node list are not modified.
- The official Linux agent and the bundled Windows agent ([`custom-v1.3.0.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.1)) are unchanged. Reporting and probe frequency are unchanged.
- Existing notifications (offline, traffic, expiry, login, the collection summary) are unchanged and are not duplicated.

## New in this release

- **巡检报告 (`/admin/inspect`, admin only).** Everything is **off** until switched on.
  - **Daily report** (default 09:00 in the hub's zone), covering the previous completed day:
    - sections you choose from 节点状态, 资源, 网络, 待办 (renewals and collections, overdue included) and 费用;
    - optionally sent only when something needs attention.
  - **Weekly report** (default Monday 09:00), covering the previous Monday–Sunday:
    - money: cost, recovery, net, coverage, confirmed payments, overdue collections, renewals due, potential savings;
    - resource and network summaries, with changes from the previous week;
    - an advisory list of what to look at;
    - the network section reads hourly rows for the whole week (single results are kept only 7 days, so on Monday the week's first hours are gone from them), and any node or target below 90% coverage is named.
  - **Anomaly alerts**, evaluated every 15 minutes over the last hour:
    - **conditions:** CPU, memory, disk, TCP connection failures, latency rise, latency spikes;
    - **thresholds:** those of 资源分析 and 网络分析;
    - **lifecycle:** pending → active → recovered, with confirmation (3), recovery (2), a 6 h cooldown, a 24 h reminder, optional recovery notices and grouped messages;
    - **unknown is not recovery:** an offline node or missing data suspends judgement;
    - **wording:** CPU and memory alerts give the mean beside the P95, and each alert says how many overlapping 1-hour checks breached and the span they cover, so recurring bursts are not read as continuous load.
  - **On the page:**
    - recent report snapshots with their window, generation time and per-channel delivery;
    - open alerts and the alert log;
    - 预览 (nothing stored or sent), 保存到历史, 发送测试 and 重新发送.
- **Delivery** goes only through the channels under 通知:
  - **channel per kind:** daily reports, weekly reports, alerts and recovery notices each choose Telegram, the webhook, both or neither (default both), changeable at any time in 巡检报告 → 设置; the existing offline, traffic, expiry and collection notifications are not affected;
  - **per-channel text:** plain Chinese text with emoji and line breaks; Telegram up to 3,800 UTF-16 units with no parse mode, the webhook (e.g. WeCom) under 1,900 bytes, every section shortened evenly;
  - **one automatic retry:** a definite failure (refused, unreachable) is retried once after 15 minutes, on the failed channel only, and survives restarts; an uncertain outcome (timeout) is recorded as such and not retried; 重新发送 keeps the earlier outcome;
  - **scheduled builds:** a busy analysis slot delays a report instead of skipping it; a failed build is recorded as 生成失败 (not a delivery failure) and tried again, 3 times a day;
  - an optional link to `/admin/inspect` carries no token;
  - the webhook payload is unchanged, with the new event values `report_daily`, `report_weekly` and `anomaly`.
- **Restarts and schedule changes:**
  - schedule and alert state persist;
  - a report runs at most once per local date;
  - missed reports are not sent in arrears;
  - preview and test send never move the schedule.
- **Heatmap colours:**
  - four palettes, shared by 资源分析 and 网络分析 and kept per browser;
  - the default is green → yellow → orange → red, and the former blue remains;
  - legends say whether the scale is fixed (CPU, memory, failure rate 0–10%) or relative to the node (latency, spread, throughput).

## Data and privacy

- **New `setting` rows:** `inspect_config`, `inspect_state`, `inspect_alerts` and `inspect_retry`, plus `inspect:report:*` and `inspect:alert:*`.
- **Retention:** 30 days of daily reports, 12 weeks of weekly reports and 90 days of alert events (configurable), well under 1 MB at the defaults.
- **Routes:** `/api/inspect*` are admin-only, and no route takes a destination. No public endpoint gains a field.

## Upgrade

- **From `v1.6.0-custom.6`:**
  1. Back up.
  2. Change the image tag to `v1.6.0-custom.7`, then run `docker compose pull && docker compose up -d`.
  3. Reload open panel tabs.
  4. Check 设置 → 时区, then in 巡检报告 → 设置 choose the channels per kind (for Telegram first: tick Telegram only), preview, and enable.
- **From earlier versions:** see `custom/DEPLOYMENT.md`.

## Rollback

- Put `v1.6.0-custom.6` back. No restore is needed: custom.6 ignores the new rows and does not expose them.
- On return, settings and stored reports are intact.

Tested on disposable databases with the released custom-v1.6.0.6 and official v1.6.0 binaries: upgrade, rollback and return, and backups in both directions.

## Measured

| Measure | Value |
|---|---|
| Hub binary in the image | amd64 +299 kB (+3.36%), arm64 +217 kB (+2.76%) |
| Panel JavaScript | +5.8 kB gzipped |
| Reports, 13 nodes | daily 71–111 ms, weekly 26–30 ms |
| Reports, 500 nodes × 3 targets | daily 5.2–6.4 s, weekly 2.1 s, in the background, one at a time |
| One alert evaluation, 500 nodes online | 0.85–1.05 s |
| Database writes during continuous weekly builds | median 0.7 ms, worst 125 ms |

## Known limitations

- There are no financial snapshots, so there is no week-on-week money comparison.
- One automatic retry, of definite failures only. A timed-out delivery is not retried (it may have arrived); use 重新发送.
- "Delivered" means the service returned success, not exactly-once.
- The weekly network section has no connection P95 or spike counts (hourly rows); the daily report keeps them.
- Changing the hub's zone can skip or repeat one report.
