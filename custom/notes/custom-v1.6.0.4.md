Fourth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It extends asset management (资产管理) with a unified base currency, multiple recovery projects per VPS, payment confirmation, collection reminders and a cash-flow calendar.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–3. New data lives in the existing `setting` table.
- The public status page, its themes and the public node list are not modified.
- The official Linux agent and its signature-verified download are untouched.
- The bundled Windows agent is unchanged: [`custom-v1.3.0.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.1).

## New in this release

- **Unified currency.**
  - Totals are converted to a base currency (default CNY): monthly cost, expected recovery, net expense, annualised figures, coverage and potential savings.
  - Table columns are converted too, and sorting compares converted amounts.
  - The original currency stays under every converted amount, and the per-currency totals remain under 按原币种查看.
- **Exchange rates.**
  - Manual rates, which take precedence.
  - Optional automatic rates from Frankfurter (frankfurter.dev, central-bank reference rates). Off by default.
  - When on, the hub fetches `https://api.frankfurter.dev/v2/rates` at most once a day. The request has no parameters and sends nothing about your nodes, amounts or currencies. It uses HTTPS only, with no redirects, a timeout, a size cap and a validated response. A failed fetch keeps the last good rates.
  - The page shows each rate's source, its date and when it is stale.
  - **A currency without a rate is never converted 1:1.** It is named, kept out of the totals, and the totals say they are incomplete.
- **Recovery projects.**
  - A node can have up to 20 projects. Each has a name, an optional counterparty nickname, amount and currency, an interval (monthly, quarterly, semiannual, yearly or every N months), the next due date, an optional reminder lead time, a status (进行中 / 已暂停 / 已结束) and private notes.
  - In the editor they appear as a compact list with an add button and expandable details.
  - Expected recovery counts active projects only.
- **已收款 (payment confirmation).**
  - The dialog shows the amount and currency received, the payment date, the period settled and the next due date, all editable.
  - Confirming records the payment and advances the due date to the date you confirm.
  - Due dates keep their agreed day across short months and leap years (01-31 → 02-28 → 03-31).
  - Double clicks, retries and a second tab showing the same period cannot record a payment twice.
  - A payment can be corrected, or undone. An undo restores the previous due date when nothing has moved it since.
  - Nothing is ever marked paid automatically, and overdue periods stay overdue until confirmed.
- **收款提醒 on 总览.**
  - Lists upcoming and overdue collections with node, project, counterparty, amount and due date, and a one-click 已收款.
  - The lead time defaults to 7 days and can be set per project.
- **Daily collection summary** through the notification channels already configured. It goes to you only, never to counterparties, once a day from 09:00, and only when something is due.
  - 09:00 is in the **hub's time zone**: 设置 → 时区, or the host's system zone when unset (UTC in the Docker image unless `TZ` is set).
  - Overdue days in the summary are counted in that zone too.
- **收支日历 (cash-flow calendar).** Renewals, expected collections, overdue collections and confirmed payments are told apart by style. The month sums are expected renewal spend, expected collections, received, and outstanding to date. Renewal actions are unchanged.
- **Design only, not implemented:** a future service inventory and security-update assistant (`custom/INVENTORY.md`).

## Migration from custom.3

- On first start, each node's Phase 7 recovery becomes one project, active or paused as it was.
- **Its next due date is left empty (需配置收款日)**, and no payment is invented. Set the due date in the node editor (资产 → 回血项目).
- The migration runs in one transaction per node and never repeats.

## Data and privacy

- Projects and payments are rows in the existing `setting` table (`asset:recv:<id>`, `asset:pay:<id>`). Settings are `asset_base`, `asset_fx_*` and `asset_recv_*`.
- Everything is served only by admin routes. None of it appears in the public or admin node list, the live stream, themes, the settings API or agent routes.
- Deleting a node deletes its projects and payments.
- Backups include them. Treat the backup file as before.

## Upgrade

- **From `v1.6.0-custom.3`:**
  1. Back up.
  2. Change the image tag to `v1.6.0-custom.4`.
  3. Run `docker compose pull && docker compose up -d`.
  4. Reload open panel tabs.
  5. Then set due dates on migrated projects, and add rates or switch on automatic rates.
- **From earlier versions:** see `custom/DEPLOYMENT.md`.

## Rollback

- Put the previous image tag back. No restore is needed.
- **custom.3** reads purposes, notes and services normally and shows no recovery. Projects, payments and settings stay untouched for when custom.4 returns. A recovery entered in custom.3 meanwhile becomes an extra project then.
- **custom.2 and official v1.6.0** ignore the fork rows. An official image also brings back automatic expiry extension (see `custom/DEPLOYMENT.md`).

These steps were tested on disposable databases with the released custom-v1.6.0.3 and official v1.6.0 binaries:
- upgrade, and a restart that finds nothing more to migrate;
- rollback and return;
- backups in both directions, including a live restore.

## Measured against custom.3

| Measure | Change |
|---|---|
| Hub binary in the image | amd64 +238 kB (+2.8%), arm64 +176 kB (+2.3%) |
| Panel JavaScript | +10.1 kB gzipped (CSS +0.3 kB) |
| `GET /api/assets`, 500 nodes, 2 projects and 24 payments each | 0.10–0.17 s |
| The same with every field at its limit (20 projects × 200 payments) | 0.37–0.52 s |

## Known limitations

- Rates are daily reference rates, not transaction rates. A payment received in another currency is recorded as received and converted at today's rate for display, not at the rate on the day.
- Projected collection dates step from the stored due date; settling several periods at once is done by setting the period and next due date in the dialog.
- 已收款 from the calendar and reminders settles the stored due date; projected periods are settled in order.
- The panel (收款提醒, calendar, 逾期 flags) counts days from the browser's date, while the daily summary uses the hub's time zone. They can differ by one day around midnight when the two zones differ. Setting 设置 → 时区 to your own zone keeps them aligned.
- A node holds at most 1,000 payment records. At the limit, new confirmations are refused with a message; existing records are never deleted to make room.
- The overdue-collection count in the asset table covers active projects only; paused projects are never overdue.
