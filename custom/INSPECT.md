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
| Network | single probe results, as 网络分析 for 24 h | single probe results, as 网络分析 for 7 d, with the previous week as the comparison |
| Sections (selectable) | 节点状态, 资源, 网络, 待办 (renewals and collections, overdue included), 费用 | 费用, 资源, 网络, 建议关注 |
| Quiet option | 只在有异常或待办时发送 (default on): a quiet day is stored as `quiet`, not sent | — |

A daylight-saving day is 23 or 25 hours long, and its window is exactly that.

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

**Messages.** A message is concise Chinese plain text: the title, the counts,
then each section.
- Each section is shortened evenly until the whole fits in 1,900 bytes
  (WeCom allows 2,048). That way a long list cannot push the money section
  out.
- The full report stays in the panel.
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
| Confirmation, N | 3 evaluations (45 minutes of breach after the first) |
| Recovery, M | 2 evaluations |
| Cooldown | 6 h: a condition that returns within 6 h of recovering is tracked and logged as `suppressed`, not notified |
| Unresolved reminder, R | 24 h; 0 is never |
| Recovery notice | on |

- **Identity:** the id is the node plus the metric, and the probe as well
  for network conditions. It is stable across restarts and renames, and the
  label is refreshed.
- **Grouping:** every event of one evaluation goes into one message, grouped
  as 新出现 / 仍未恢复 / 已恢复, with at most 8 lines per group. The webhook
  event is `anomaly`.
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
- **Marked before building:** a crash mid-report does not send it twice.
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

`notify::deliver_now` sends to each configured channel, with the existing
retries for each channel. It is not the queue the upstream alerts use, so
inspection traffic cannot delay or drop them. Every outcome is recorded per
channel: delivered or failed, attempts, and the error.

| Status | Meaning |
|---|---|
| `not_sent` | built and not sent (a preview, or 保存到历史) |
| `quiet` | a scheduled daily report with nothing to say, under 只在有异常或待办时发送 |
| `sent` / `partial` / `failed` | every channel / some / none returned success |
| `no_channel` | no channel configured: stored, not sent |
| `suppressed` | an alert inside its cooldown |
| `off` | a recovery with recovery notices off, or a closed condition |

- **No exactly-once guarantee.** "Delivered" means the service returned
  success. A retry after a lost response can duplicate a message.
- **Retries:** a failed scheduled report is not retried automatically.
  重新发送 on its snapshot sends it again. A failed alert is retried by its
  next reminder.
- **Payload contracts are unchanged.** The webhook still receives `event`,
  `node`, `title` and `message`, through the same template. The new event
  values are `report_daily`, `report_weekly` and `anomaly`.
- **Escaping:** values are substituted in one pass and JSON-escaped, so a
  node or project name containing `"`, `{{site}}` or markup arrives as text.
  A router test sends such a name to a real local webhook. A channel template
  that renders Markdown renders such names as upstream alerts do.

## Preview, manual runs, test send

All of these use the window the schedule would use now. None of them
changes `inspect_state`, the alert state, or a future scheduled send.

| Action | Builds | Stores | Sends |
|---|---|---|---|
| 预览每日 / 预览每周 | ✓ | — | — |
| 保存到历史 (from a preview) | ✓ | ✓ (`manual`) | — |
| 发送测试 (from a preview) | ✓ | ✓ (`test`) | ✓ |
| 重新发送 (a stored snapshot) | — | updates its delivery record | ✓ |

## Storage and retention

Everything is stored in `setting` rows: no schema change and no new table.

| Key | Content | Size |
|---|---|---|
| `inspect_config` | settings | ~0.5 kB |
| `inspect_state` | last daily/weekly date, last evaluation slot | ~60 B |
| `inspect_alerts` | open alerts, recent recoveries for the cooldown | ~0.2 kB per open alert |
| `inspect:report:<ts>-<kind>` | one snapshot | 2–3 kB (13 or 500 nodes alike: lists are capped) |
| `inspect:alert:<ts>-<seq>` | one alert event | ~0.15 kB |

- **Retention:** 30 days of daily reports, 12 weeks of weekly reports and
  90 days of alert events, all configurable. Pruning runs after each stored
  report, each evaluation and each settings change, and alert events are also
  capped at 5,000.
- **At the defaults, roughly:** 42 reports × 3 kB plus the alert events,
  well under 1 MB.

## API (admin only)

| Route | |
|---|---|
| `GET /api/inspect` | settings, defaults, schedule state, zone, channel presence, report summaries, open alerts, the latest 200 alert events |
| `PUT /api/inspect/config` | settings, validated: time `HH:MM`, weekday 1–7, known sections, confirmation and recovery 1–24, cooldown ≤ 168 h, reminder ≤ 720 h, bounded retention |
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
| Daily report | 111 ms | 6.1 s (5.9 s CPU) |
| Weekly report | 137 ms | 13.5 s (13.3 s CPU) |
| One alert evaluation | — | 0.85 s with all 500 online (6,000 conditions), 4 ms all offline |
| Hub RSS | — | 34 MB idle, 118 MB peak while building |
| Writes during continuous weekly builds | — | median 0.7 ms, worst 125 ms (idle worst 5 ms) |
| Database growth | ~3 kB per report, ~0.15 kB per alert event | same |

At the stress scale, the weekly build holds one of the two analysis slots for
about 13 s once a week.

## Limitations

- There are no financial snapshots, so there is no week-on-week money
  comparison.
- Alerts judge one hour. A condition shorter than the confirmation period is
  never notified. That is deliberate.
- A failed scheduled report is not retried automatically.
- Changing the hub's zone can skip or repeat one report.
- Plain text only: a channel template that renders Markdown may format
  administrator-provided names.
