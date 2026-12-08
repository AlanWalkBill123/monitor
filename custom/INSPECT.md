# 巡检报告: automated inspection (Phase 10)

Daily and weekly reports, and notifications for sustained anomalies. They are
built from what Phases 7.1–9 already compute, and sent only through the
channels configured under 通知. Everything is **off** until it is switched
on in 巡检报告 → 设置.

- Hub: `src/inspect.rs` (configuration, scheduling, reports, alert lifecycle,
  delivery records, history, routes).
- Shared rules: `src/verdict.rs` ports the panel's money, resource and
  network verdicts. `custom/fixtures/verdicts.json` holds the panel and the
  hub to the same answers: `cargo test verdict` and
  `web-admin/src/lib/verdicts.test.ts` both run it, and both check that their
  default thresholds are equal.
- Panel: `web-admin/src/pages/Inspect.tsx`. Heatmap palettes:
  `web-admin/src/lib/palette.ts` and `components/HeatGrid.tsx`.

Nothing here collects data. Nothing changes a node, probe, price or
intention, nothing contacts a recovery counterparty, and nothing runs on an
agent. Agents, probe targets and intervals are unchanged.

## Reports

| | Daily (每日巡检) | Weekly (每周运行报告) |
|---|---|---|
| Default | off, 09:00 | off, Monday 09:00 |
| Window | the previous completed local day `[D-1 00:00, D 00:00)` | the previous completed Monday–Sunday |
| Zone | the hub's (设置 → 时区), shown on the page | same |
| Resources | minute rows, as 资源分析 for 24 h | hourly rows, as 资源分析 for 7 d (P95 of hourly means) |
| Network | single probe results, as 网络分析 for 24 h | **hourly rows** for the whole week and for the week before (see below) |
| Sections (selectable) | 节点状态, 资源, 网络, 待办 (renewals and collections, overdue included), 费用 | 费用, 资源, 网络, 建议关注 |
| Quiet option | 只在有异常或待办时发送 (default on): a quiet day is stored as `quiet`, not sent | — |

A daylight-saving day is 23 or 25 hours long, and its window is exactly that.

**The weekly network section reads hours.** Single probe results are kept
for 7 days. On Monday at 09:00 the previous week began 7 days and 9 hours
earlier, so its first 9 hours are already gone from them (more when the
report runs later in the week). Read from single results, the section would
present six and a half days as the week. It therefore reads `ping_hour`,
which holds the whole week, at one resolution for the week and for the week
before it, as 网络分析 does for 30 days:
- P50 is the hourly-median approximation (≈); there is no connection P95,
  mean or spike count, and the line says so: 「小时汇总（P50≈，无单次连接 P95
  和尖峰）」. Nodes are then 证据有限 rather than 稳定, as on 网络分析.
- Failure rates stay exact, because hours keep exact counts.
- Any node × target with recorded rounds below 90% of the week is counted
  and named with its lowest coverage, in both reports. Resources do the same
  in the weekly report.
- When the hub's retention (设置 → 数据保留) is shorter than the report's
  reach, the resource and network sections open with 「数据只保留 N 天，本期
  开头已被清理，统计不完整」.

`the_weekly_report_reads_a_whole_week_past_the_raw_retention` builds the
weekly report at a Monday 09:00 with single results pruned to 7 days: single
results hold fewer than the week's 10,080 rounds, hours hold all of them, and
the report reads hours and reports no gap.

- **节点状态:** online now, offline nodes, and nodes with less than 90%
  coverage in the window.
- **资源:** the Phase 8 verdicts. These are resource pressure, low
  utilisation, roomy and insufficient data. They keep the same protections:
  important, backup, free, covered, marked 到期不续, excluded, and offline. A
  node marked insufficient is not judged.
- **网络:** the Phase 9 indicators per node and target. There is never a
  ranking across targets.
  - TCP connection failures are not called packet loss.
  - Peak degradation names what moved: P50, P95, or failures at peak.
  - Shared observations need common dates, and say that they show coincidence,
    not cause.
  - The weekly report lists the changes from the previous week: improvements
    and declines.
- **待办:** renewals due within the 到期提醒 days, plus collections in their
  reminder lead and overdue. This summarises the obligations; the separate
  renewal and collection reminders keep working unchanged.
- **费用:** monthly-equivalent cost, expected recovery, net and coverage, in
  the base currency.
  - Amounts lacking a rate are left out and named, never converted 1:1.
  - The daily report says these are monthly equivalents, not that day's cash.
  - The weekly report adds:
    - payments confirmed in the window, by date received;
    - outstanding overdue collections;
    - renewals due in the next 30 days at their full cycle price;
    - potential savings, with nodes marked 到期不续 and renewal-review
      candidates kept apart and not double-counted.
  - No financial snapshot is stored, so there is no week-on-week money
    comparison. The report says so.
- **建议关注:** an advisory list, in this order: overdue collections, resource
  pressure, then low-utilisation paid nodes. It never acts.

**Snapshots.** Every stored report is a snapshot. It is not recomputed
later, and the page says so.

**Messages.** A message is concise Chinese plain text with emoji and line
breaks: the title, the counts, then each section. Each channel gets its own
text, cut to its own limit:

| Channel | Limit used | Format |
|---|---|---|
| Telegram | 3,800 UTF-16 units (the Bot API counts UTF-16 up to 4,096; the rest is left for the title and the text template) | plain text: the hub's Telegram messages carry no `parse_mode`, so nothing is interpreted and nothing needs escaping |
| Webhook (WeCom and others) | 1,900 bytes (WeCom allows 2,048, Discord 2,000 characters) | plain text through the configured body template, JSON-escaped |

- Each section is shortened evenly until the whole fits, so a long list
  cannot push the money section out. A section keeps up to 20 items in the
  snapshot; Telegram usually has room for all of them, the webhook text shows
  fewer and says how many lines were left out.
- The full report stays in the panel, which shows each channel's text with
  its size.
- When `--site` is set and 通知里附面板链接 is on, the last line is
  `<site>/admin/inspect`, which carries no token.

## Anomaly notifications

Alerts are evaluated every 15 minutes, over the last hour. They use the
thresholds of 资源分析 and 网络分析; there is no second set.

| Condition (id) | Breach | Defaults |
|---|---|---|
| CPU (`res:<node>:cpu`) | P95 of the last hour's minute means ≥ 资源偏紧 CPU | 80% |
| Memory (`res:<node>:mem`) | P95 ≥ 资源偏紧 memory; skipped when capacity changed in the hour | 85% |
| Disk (`res:<node>:disk`) | latest used ≥ 磁盘偏紧 | 90% |
| Connection failures (`net:<node>:<probe>:fail`) | last hour failure rate ≥ threshold **and** failures ≥ minimum | 2%, 5 |
| Latency (`net:<node>:<probe>:latency`) | last hour P50 above the previous 24 h P50 by ≥ 15 ms **and** ≥ 20% | 15 ms, 20% |
| Spikes (`net:<node>:<probe>:spikes`) | spikes (Phase 9 definition) ≥ 1% of answers **and** ≥ 5 | 1%, 5 |

**Different windows.** The analysis pages judge whole ranges: 24 hours to 90
days. An alert judges the last hour. A node can therefore alert without being
resource-tight on 资源分析, or the other way round. The settings dialog and
this document say so.

**Peak degradation is reported, not alerted.** It is a daily pattern, and the
reports cover it.

**Not duplicated:** offline, traffic and expiry alerts stay with the existing
notifications. An offline node is not an inspection alert.

**Unknown is not recovery.** A condition reads as *unknown* in these cases:
- the node is offline;
- minute coverage in the hour is below 50%;
- probe results are fewer than half the expected rounds, with a minimum of 10;
- the probe's series began within the hour (target or interval changed);
- for latency, the 24 h baseline has under 30% of its rounds.

Unknown changes nothing: a pending alert stays pending, and an active one
stays active. An offline node's history is not even read.

### Lifecycle

```
normal ──breach──▶ pending ──N breaches in a row──▶ active ──M normals in a row──▶ recovered (→ normal)
           pending ──normal──▶ normal (nothing sent)
           active ──still breaching for R hours──▶ reminder
           active ──condition no longer evaluated (node deleted, probe unassigned, category off)──▶ closed, no recovery notice
```

| Setting | Default |
|---|---|
| Confirmation, N | 3 evaluations, 30 minutes apart first to last |
| Recovery, M | 2 evaluations |
| Cooldown | 6 h: a condition that returns within 6 h of recovering is tracked and logged as `suppressed`, not notified |
| Unresolved reminder, R | 24 h; 0 is never |
| Recovery notice | on |

- **Identity:** the id is the node plus the metric, and the probe as well
  for network conditions. It is stable across restarts and renames, and the
  label is refreshed.
- **Grouping:** every event of one evaluation goes into one message per
  channel, grouped as 新出现 / 仍未恢复 / 已恢复, with at most 8 items per
  group for the webhook and 24 for Telegram. The webhook event is `anomaly`.
  Alerts and reminders go to the channels chosen for 异常告警, recoveries to
  those chosen for 恢复通知; a channel in both gets one message with both.
- **Overlapping windows, not continuous load.** Each evaluation looks at the
  last hour, every 15 minutes, so consecutive windows overlap by 45 minutes.
  Three breaching evaluations in a row mean the condition recurred over about
  1.5 hours, not that it held every minute, and a CPU P95 at 80% needs only 3
  of an hour's 60 minutes at 80%. The message therefore says:
  - for CPU and memory, the **mean** beside the P95 (P95 high and mean low is
    bursts; both high is sustained load);
  - for a new alert, when the first breaching window began, how many
    evaluations breached in a row and the span they cover:
    「21:16 起连续 3 次检查超出，覆盖约 1.5 小时」;
  - for a reminder, the evaluations with data since then and how many of
    them breached: 「自 12-06 21:16 起，有数据的 96 次检查中 90 次超出」;
  - one closing line explaining the overlap and the P95/mean reading.
- **Persistence:** the open alerts and recent recoveries live in
  `inspect_alerts`, written *before* anything is sent. A crash during
  delivery therefore never notifies twice, though it may drop that one
  notice. Upstream alerts take the same trade.

## Scheduling and restarts

One loop checks once a minute. With everything off, it reads two settings
and stops.

- **Due:** a report is due when it is enabled, the local time is at or past
  its time, and, for the weekly report, it is the right weekday. It must also
  not have run for that local date: `inspect_state.daily_last` or
  `weekly_last`.
- **Analysis slot busy:** the report stays due and the next minute's check
  tries again. Contention delays a report; it never skips it (unless it
  lasts past the end of the day).
- **Build attempts:** each scheduled build is counted (`inspect_state.tries`)
  before it starts. A build that fails is stored as a report with status
  `build_failed` and the error, which is distinct from a delivery failure, and
  is tried again 15 minutes later, 3 times in all on that day. A build that
  crashes the hub counts as an attempt, so it cannot loop.
- **Marked done before sending:** once a build succeeds, the day is marked
  done before anything is sent, so a crash while sending does not send it
  twice.
- **Missed windows:** there is no backlog.
  - A hub down at 09:00 that returns the same day sends that day's report
    late.
  - A hub down all day skips it.
- **Changing the time:**
  - Moving it earlier, before today's report ran, makes it due now.
  - Moving it later after today's report ran does not send another.
- **Changing the zone:** dates follow the new zone. Around the switch, one
  report can be skipped or arrive twice, once per local date. That is
  documented, not prevented.
- **Evaluation slots:** a quarter-hour slot is recorded (`eval_last`) before
  it runs. A restart within a slot does not evaluate it again, and missed
  slots are not replayed.
- **No overlap:**
  - One inspection job runs at a time, scheduled or by hand. A second manual
    run gets 503.
  - Reports and evaluations take a slot of the 资源分析 / 网络分析 gate (2
    slots), and are built on a blocking thread with the read-only connection.
  - They never touch ingestion, aggregation, the expiry reminders or the
    collection summary.

## Delivery

`notify::deliver_to` sends each channel its own message, immediately. It is
not the queue the upstream alerts use, so inspection traffic cannot delay or
drop them, and the offline, traffic, expiry, sign-in and collection
notifications keep their routing: every configured channel, as before.

### Channel selection

巡检报告 → 设置 → 通知渠道 chooses, among the channels configured under 通知,
where each kind goes:

| Kind | Default |
|---|---|
| 每日报告 | Telegram and Webhook |
| 每周报告 | Telegram and Webhook |
| 异常告警和提醒 | Telegram and Webhook |
| 恢复通知 | Telegram and Webhook |

- The setting is `inspect_config.channels` (`daily`, `weekly`, `alerts`,
  `recovery`, each a list of `telegram` / `webhook`). It takes effect on the
  next message, with no restart.
- A channel selected but not configured is skipped, and the page says so. An
  empty list sends that kind nowhere (it is still built and stored).
- Credentials are those of 通知; nothing new is stored.

### Outcomes and the one automatic retry

Every outcome is recorded per channel: delivered or not, attempts, the
error, and whether the failure was **definite** or **uncertain**.

| Outcome | When | Retried? |
|---|---|---|
| delivered | 2xx | — |
| definite failure | the far end answered with an error (4xx, 5xx), or no connection was made | once, 15 minutes later, that channel only |
| uncertain | timed out, or the connection broke after the request went out: it may have arrived | **no**; recorded as 「结果不确定」 with 「可能已送达」 |

- Within the first send, a channel is tried again at once (up to 3 times,
  10 s apart) only after a definite, transient failure (429, 5xx, no
  connection), as before. An uncertain outcome is no longer repeated there.
- **The automatic retry** (设置 → 发送失败时自动重试一次, on by default): a
  scheduled report or an alert notification that failed definitely on a
  channel is queued in `inspect_retry` with the exact text that failed, and
  sent once more 15 minutes later to that channel only. Channels that
  succeeded are never sent again. The queue survives restarts; an entry is
  taken off before it is sent, so a crash mid-retry loses it rather than
  sending a third time. At most 50 entries are kept.
- The retry is skipped (and recorded as not retried) when the channel has
  since been removed, deselected for that kind, or retries switched off.
- The original failure and the retry's result are both kept on the delivery
  record, and the status is recomputed.
- Test sends and 重新发送 are not retried automatically. 重新发送 keeps the
  earlier outcome under 之前的发送 (up to 10) and drops a pending automatic
  retry for that report, since it replaces it.

| Status | Meaning |
|---|---|
| `not_sent` | built and not sent (a preview, or 保存到历史) |
| `quiet` | a scheduled daily report with nothing to say, under 只在有异常或待办时发送 |
| `build_failed` | the report could not be built (nothing was sent); see Scheduling |
| `sent` / `partial` | every channel / some channels delivered (after any retry) |
| `retrying` | nothing delivered yet; a retry is queued |
| `uncertain` | nothing confirmed, and at least one outcome is uncertain |
| `failed` | every channel failed definitely |
| `no_channel` | no selected channel is configured: stored, not sent |
| `suppressed` | an alert inside its cooldown |
| `off` | a recovery with recovery notices off, or a closed condition |

- **No exactly-once guarantee.** "Delivered" means the service returned
  success. An uncertain outcome is not retried automatically for this reason.
- **Payload contracts are unchanged.** The webhook still receives `event`,
  `node`, `title` and `message` through the same template, and Telegram the
  same `chat_id` and `text`. The new event values are `report_daily`,
  `report_weekly` and `anomaly`.
- **Escaping:** Telegram text is plain (no parse mode), so names arrive as
  typed. Webhook values are substituted in one pass and JSON-escaped, so a
  node or project name containing `"`, `{{site}}` or markup arrives as text.
  Tests send such names to a local Telegram endpoint and a local webhook.
- **Tests never reach a real service.** The Telegram base URL is replaced
  only in test builds (`#[cfg(test)]`); a release build always calls
  `api.telegram.org`, and nothing at run time can change that.

## Preview, manual runs, test send

All of these use the window the schedule would use now. None of them
changes `inspect_state`, the alert state, or a future scheduled send.

| Action | Builds | Stores | Sends |
|---|---|---|---|
| 预览每日 / 预览每周 | ✓ | — | — |
| 保存到历史 (from a preview) | ✓ | ✓ (`manual`) | — |
| 发送测试 (from a preview) | ✓ | ✓ (`test`) | ✓ |
| 重新发送 (a stored snapshot) | — | updates its delivery record, keeping the earlier one | ✓ (no automatic retry) |

## Storage and retention

Everything is stored in `setting` rows: no schema change and no new table.

| Key | Content | Size |
|---|---|---|
| `inspect_config` | settings | ~0.5 kB |
| `inspect_state` | last daily/weekly date, last evaluation slot, today's build attempts | ~60–150 B |
| `inspect_retry` | queued retries with their text | ≤ 50 × ~2–4 kB, usually empty |
| `inspect_alerts` | open alerts, recent recoveries for the cooldown | ~0.2 kB per open alert |
| `inspect:report:<ts>-<kind>` | one snapshot, with each channel's text | 6–10 kB (13 or 500 nodes alike: lists are capped at 20 items) |
| `inspect:alert:<ts>-<seq>` | one alert event, with its per-channel delivery records | ~0.15 kB, ~0.5 kB when sent |

- **Retention:** 30 days of daily reports, 12 weeks of weekly reports and
  90 days of alert events, all configurable. Pruning runs after each stored
  report, each evaluation and each settings change, and alert events are also
  capped at 5,000.
- **At the defaults, roughly:** 42 reports × 10 kB plus the alert events,
  well under 1 MB.

## API (admin only)

| Route | |
|---|---|
| `GET /api/inspect` | settings, defaults, schedule state, zone, configured channel ids, report summaries, open alerts, the latest 200 alert events, queued retries (without their text) |
| `PUT /api/inspect/config` | settings, validated: time `HH:MM`, weekday 1–7, known sections, channel ids `telegram`/`webhook` only, confirmation and recovery 1–24, cooldown ≤ 168 h, reminder ≤ 720 h, bounded retention |
| `POST /api/inspect/run` | `{kind: daily\|weekly, send?, keep?}` |
| `GET /api/inspect/reports/{id}` | one snapshot |
| `POST /api/inspect/reports/{id}/send` | send a snapshot again |

- Every route requires the admin session. Every one is covered by a 401 test
  without it.
- No public route or frame gains a field. A test checks that `/api/nodes` and
  `/api/settings` carry none of the new data.
- The routes take no URL or destination: messages go only to the configured
  channels.

## Heatmap palettes

The shared HeatGrid offers four six-step palettes, each with its own light
and dark steps:

1. 经典监控 green → yellow → orange → red (the new default);
2. 柔和绿→红;
3. 无障碍蓝→橙, which does not rely on red/green;
4. 原蓝色渐变 (the previous look).

- The choice is kept in this browser under `monitor.heatmap.palette`. Both
  analysis pages share it, and they follow a change made in another tab.
- Missing data stays dashed, and thin cells keep their dotted outline.
  Tooltips and legends are unchanged.
- **Scales are labelled.** CPU and memory (0–100%) and failure rate (0–10%,
  10% and above darkest) are **固定刻度**. Latency, spread and network
  throughput are **相对刻度**: colour shows high or low within that node only,
  and red is not a fault. There is no latency threshold, because distance
  sets the level.

## Measured

Same machine as the Phase 8/9 measurements.

| | Realistic (13 nodes, 3 targets) | Stress (500 nodes × 3 targets, 15.1 M results, 5 M minute rows) |
|---|---|---|
| Daily report | 71–111 ms | 5.2–6.4 s |
| Weekly report | 26–30 ms (hourly network rows) | 2.1 s (13.5 s before the weekly network section moved to hours) |
| One alert evaluation | 11 ms | 0.85–1.05 s with all 500 online (6,000 conditions), 4–8 ms all offline |
| Hub RSS | — | 34 MB idle, 118 MB peak while building |
| Writes during continuous weekly builds | — | median 0.7 ms, worst 125 ms (idle worst 5 ms) |
| Database growth | ~10 kB per report, ~0.5 kB per notified alert event | same |

At the stress scale, the daily build holds one of the two analysis slots for
about 6 s once a day and the weekly build about 2 s once a week. RSS and
write latency were measured with the raw weekly build, the heavier one.

## Limitations

- There are no financial snapshots, so there is no week-on-week money
  comparison.
- Alerts judge one hour. A condition shorter than the confirmation period is
  never notified. That is deliberate.
- One automatic retry only, of definite failures. An uncertain delivery
  (timeout) is not retried, so it may be missing; 重新发送 is the remedy.
- The weekly network section is at hourly resolution: no connection P95 or
  spike counts for the week (the daily report keeps them).
- Changing the hub's zone can skip or repeat one report.
- Plain text only: a channel template that renders Markdown may format
  administrator-provided names.
