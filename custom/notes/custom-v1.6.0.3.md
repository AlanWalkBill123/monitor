Third enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds VPS asset management (资产管理).

## Upstream functionality (unchanged)

- Same schema (15) and settings as v1.6.0, v1.6.0-custom.1 and v1.6.0-custom.2. No migration runs.
- The public status page, its themes and the public node list are not modified. They gain no new field.
- The official Linux agent's install, upgrade and signature-verified download are untouched.
- The bundled Windows agent is unchanged: [`custom-v1.3.0.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.1).

## New in this release

- **资产管理 page** (`/admin/assets`, admin only):
  - **Totals per currency:** monthly equivalent cost and expected recovery, monthly and annualised net, coverage, and the potential saving from nodes marked 到期不续.
  - **Counts:** 已覆盖成本, 部分回血, 未回血, 暂无用途, 未填成本 and 币种不同.
  - **Asset table:** filter by status, provider, currency or purpose; sort; change the renewal intention inline. On phones it becomes stacked cards.
- **续费日历:** a month grid of renewal dates.
  - The node's stored expiry shows solid. Later dates are projected one billing cycle at a time and labelled 预计.
  - 到期不续 nodes are struck through and never projected.
  - Each month shows its expected payments per currency.
  - 已续费 opens the same guarded renewal dialog as 总览.
- **资产 tab in the node editor:**
  - purpose tags, with custom labels allowed and 暂无用途 standing alone
  - 重要节点
  - 续费意向: 未决定, 继续持有, 待观察 or 到期不续
  - provider
  - "确认为免费机器"
  - expected recurring recovery: amount, currency, and a monthly, quarterly, semiannual or annual cycle
  - a service list and private notes

  Monthly cost, recovery, net and coverage update as you type.
- **总览:** a compact asset card below 续费提醒, with cost, recovery and net per currency, 到期前待决定, and 暂无用途.

## How the figures are calculated

- Figures are normalised recurring amounts, not cash flow: a $60 yearly plan counts as $5 a month.
- Recovery is an *expected* amount, not money received.
- Currencies are never added together or converted.
- A price of 0 counts as 未填成本 (unknown) unless the node is confirmed free. Unknown, one-off and unrecognised cycles are kept out of the totals.

## Advisory only

- Nothing acts on the renewal intention or the purpose. The automatic expiry extension (`auto_renew`) behaves exactly as in custom.2.
- When it is on and a node is marked 到期不续, the editor, the table and the calendar show that the two conflict.

## Data and privacy

- Each node's record is one row in the existing `setting` table (`asset:node:<id>`). There is no new table and no new column.
- Records are served only by admin routes: `GET /api/assets`, `GET /api/assets/{id}` and `PUT /api/assets/{id}`.
- They never appear in the public or admin node list, the live stream, themes, the settings API or any agent route.
- Deleting a node deletes its record.
- Records are included in 数据 → 备份. Treat the backup file as before: it already holds node tokens.

## Upgrade

- **From `v1.6.0-custom.2`:** back up, change the image tag to `v1.6.0-custom.3`, then run `docker compose pull && docker compose up -d`. No migration. Every node starts as 未分类 / 未决定 with no recovery.
- **From official v1.6.0:** follow `custom/DEPLOYMENT.md`.

## Rollback

- Put the previous image tag back (custom.2 or official v1.6.0). No restore is needed for the asset data: the rows stay in `setting`, unread by older builds, and come back when custom.3 runs again.
- Nodes deleted while rolled back leave their record behind. Ids are never reused, so no other node picks one up. custom.3 ignores such a row and removes it on the next asset save.
- An official image also brings back automatic expiry extension (see `custom/DEPLOYMENT.md`).

These steps were tested with the released custom-v1.6.0.2 and official v1.6.0 binaries on disposable databases: upgrade, rollback in place, deleting a node while rolled back, and restoring backups in both directions.

## Measured against custom.2

| Measure | Change |
|---|---|
| Hub binary in the image | amd64 +78 kB (+0.93%), arm64 +66 kB (+0.87%) |
| Panel JavaScript | +10.7 kB gzipped |
| Idle memory | unchanged within noise |
| `GET /api/assets` at 500 nodes with every field at its limit | 77 ms median, 507 kB |

## Known limitations

- One recovery source per node.
- No exchange rates. Coverage is per currency, so a node whose cost and recovery are in different currencies shows no net figure of its own.
- An overdue node that hasn't been renewed still shows projected future dates (预计).
- The calendar's "today" follows the browser, not the hub's time zone.
