# Enhanced Monitor Hub: upgrade, verification and rollback (Docker Compose)

This applies to a deployment that runs the **official** image
`ghcr.io/monitor-probe/monitor:<version>` with Docker Compose, keeping its data
in a volume mounted on `/data`.

The enhanced image is a drop-in replacement for the same upstream version:

| Enhanced image | Upstream base | Database schema |
|---|---|---|
| `ghcr.io/alanwalkbill123/monitor:v1.6.0-custom.1` | v1.6.0 | 15, the same as upstream v1.6.0 |

The image layout, user (65534), port (28080), entrypoint (`--db /data/monitor.db`),
volume path and command-line flags are all upstream's. Only the `image:` line of
the compose file changes.

## 0. Before you start

- Upgrade from **official v1.6.0**. On an older official version, upgrade to the
  official v1.6.0 first and check that it works. Then switch to the enhanced
  image.
- Note the image the service runs now, so you can roll back to it exactly:
  ```sh
  docker compose images            # or: docker inspect --format '{{.Config.Image}}' <container>
  ```
- Agents need no change. Linux agents keep using the official agent and its
  signature check.

## 1. Back up (consistent)

Take **both** backups.

**a. Database snapshot from the panel (the hub keeps running).** In the panel go
to 数据 → 备份 and download the file. The hub writes it with SQLite
`VACUUM INTO`, which gives a consistent copy even while agents report.

**b. Whole volume while stopped.** This includes `themes/` and any installed
themes. The database is only guaranteed consistent when the hub is stopped,
because SQLite WAL keeps recent writes in `monitor.db-wal`.
```sh
docker compose stop monitor
docker run --rm -v <volume-name>:/data:ro -v "$PWD":/backup busybox \
  tar -C /data --exclude ./monitor-ai.state -cf /backup/monitor-data-$(date +%F).tar .
```
`--exclude ./monitor-ai.state` (custom.12 and later): the AI integration's
state file stays out of backups, so a restore can be recognised and every AI
credential voided (custom/AI.md, "备份与恢复"). On older hubs the file does not
exist and the option changes nothing.
`<volume-name>` is shown by `docker volume ls`. It is usually
`<project>_<volume>`. For a bind mount, copy the host directory with
`cp -a` while the hub is stopped.

Keep the backups off the server as well.

## 2. Replace the image

In `docker-compose.yml` change **only** the image:
```yaml
services:
  monitor:
    image: ghcr.io/alanwalkbill123/monitor:v1.6.0-custom.1   # was ghcr.io/monitor-probe/monitor:1.6.0
    # ports, volumes, environment, command: leave unchanged
```
Then run:
```sh
docker compose pull monitor
docker compose up -d monitor
docker compose logs --tail=50 monitor
```
Volumes, environment variables (`TZ`, …) and flags (`--site`, `--listen`, …)
carry over unchanged.

## 3. Verify

1. Sign in with the existing password. You should land on **总览**.
2. Node count, names, expiry dates, prices and groups are unchanged. Settings
   (site name, notification channels, `notify_expiry`) are unchanged.
3. Agents show online again within a minute.
4. 节点 → the `已过期` and `即将到期` filters work.
5. 设置 → **在线节点自动顺延到期时间** is **on**, as upstream behaves. Switch
   it **off** if online nodes should not be treated as renewed. Switching it
   changes no existing date.
6. If `notify_expiry` should be 30 days: 通知 → 到期提醒 → `30`.
7. Optional: add a test node and copy its Linux install command. The hub must
   still relay the signed official agent from `/agent/x86_64`.

## 4. Roll back

### In place, to the previous image (fast)

Put the previous `image:` line back, then run:
```sh
docker compose up -d monitor
```
The enhanced v1.6.0 build makes no database migration, so official v1.6.0 opens
the same database. This was tested in CI: data, settings and agents all
survived.

### From the backup (exact pre-upgrade state)

```sh
docker compose stop monitor
docker run --rm -v <volume-name>:/data -v "$PWD":/backup busybox \
  sh -c 'rm -rf /data/* && tar -C /data -xf /backup/monitor-data-<date>.tar && rm -f /data/monitor-ai.state && chown -R 65534:65534 /data'
# restore the previous image: line, then
docker compose up -d monitor
```
`rm -f /data/monitor-ai.state` makes sure a backup taken with an older
procedure cannot bring the AI state back: custom.12 and later then void every
AI credential at startup, and each must be reissued on 外部接入.

**Rolling back from custom.12 or later to custom.11 or earlier:** first
remove `--ai-listen`, `--ai-allow-peer` and `--ai-invalidate-all` from the
compose `command:` (and the `28082` port line). Older hubs refuse unknown
options and would not start. The `ai*` setting rows stay inert; 外部接入 →
设置 has no cleanup to do first, but 「删除全部接入数据」 (API
`DELETE /api/ai-admin/data`) removes them if wanted.
This discards everything written after the backup: renewals, history and
settings.

### What rollback changes

- **Automatic expiry extension comes back, whichever rollback you use.**
  Official images ignore the `auto_renew` setting. On their next quarter-hour
  pass they roll forward the expiry date of every online node past its date,
  and send 「已自动续期」.
  - **Restoring a backup does not prevent this.** The restored data is simply
    rolled forward on that pass.
  - To avoid it, renew or update the affected nodes' dates before rolling
    back, or keep their agents disconnected until you have.
- The dashboard, the `已过期` filter and the overdue section of the daily
  digest disappear. The stored `auto_renew` key stays in the database, unused
  and harmless.

## Database migration limitations

- Roll back in place **only to the same upstream base version** (v1.6.0 for
  `v1.6.0-custom.N`).
- Later enhanced releases will follow later upstream versions, and those can
  migrate the schema. An older binary does not refuse a database stamped by a
  newer one, so running an older image on a migrated database is unsupported
  and may misbehave silently. In that case restore the backup taken before the
  upgrade.
- A test database opening successfully proves only that the schema is
  compatible. It does not prove a production rollback is safe. Always keep the
  pre-upgrade backup until the new version has run well for some time.
- Never run two hubs, of any image, on the same volume at the same time.

## Upgrading the enhanced hub later

- Always move to the next **enhanced** image (`v<upstream>-custom.<n>`). The
  update page's hub card compares against upstream releases. An official
  image named there would drop the enhanced features and bring back automatic
  expiry extension.
- `v1.6.0-custom.1` → `v1.6.0-custom.2` is a drop-in image change, with the
  same schema and settings. It adds the bundled Windows agent, `/install.ps1`,
  and the Windows install, update and uninstall commands in the panel.
- **Rolling back from custom.2 to custom.1 or to official v1.6.0:**
  - Windows agents keep reporting, because the protocol is unchanged.
  - Those hubs lack `/install.ps1` and the Windows update card.
  - Their update page lists Windows nodes among the Linux agents. Do not run
    the Linux command on them.
- `v1.6.0-custom.2` → `v1.6.0-custom.3` (asset management) is also a drop-in
  image change:
  - The schema stays 15. Asset records are new rows in the existing `setting`
    table (`asset:node:<id>`). Nothing migrates on upgrade, and every node
    starts as 未分类 / 未决定 with no recovery.
  - Back up first as usual. From custom.3 on, the backup also holds the asset
    records: purposes, recovery amounts, notes and service lists.
- **Rolling back from custom.3 to custom.2 or to official v1.6.0:** change the
  image in place. No restore is needed for the asset data.
  - The asset rows stay in `setting`, unread.
  - Nodes deleted while rolled back leave their record behind. Ids are never
    reissued, so no other node picks it up. When custom.3 is back, it ignores
    such a row and removes it on the next asset save.
  - The usual auto-renew caveat for official images (above) still applies.

- `v1.6.0-custom.3` → `v1.6.0-custom.4` (unified currency, recovery projects,
  payments) is a drop-in image change, with the same schema (15):
  - **On first start**, each node's Phase 7 recovery becomes one recovery
    project. It keeps the amount, currency and cycle, and is paused if the
    recovery was switched off.
  - **No due date is invented.** Each migrated project shows 需配置收款日
    until you set its next due date in the node editor (资产 → 回血项目). No
    payment is created.
  - The log says `moved the expected recovery of N nodes into recovery
    projects`. A restart moves nothing again.
  - **Base currency:** CNY by default; change it under 资产管理 → 币种与汇率设置.
  - **Rates:** none until you add manual rates or switch on automatic ones.
    Until then, amounts in other currencies show 缺汇率 and the totals say
    they are incomplete. With automatic rates on, the hub fetches
    `https://api.frankfurter.dev/v2/rates` at most once a day. The request
    carries no data of yours. Allow that outbound HTTPS request if the host
    restricts egress.
  - **Daily collection summary:** sent from 09:00 **in the hub's time zone**
    through the channels already configured under 通知, only when something is
    due. Switch it off in 币种与汇率设置.
  - The hub's zone is 设置 → 时区. When that is unset, the image uses its
    system zone, which is UTC unless the container sets `TZ`. With it unset,
    the summary arrives at 09:00 UTC, which is 17:00 in China.
  - Check the zone in 设置 → 时区, or in the startup log line `dates follow …`.
  - Reload any open panel tab after upgrading. A tab loaded from custom.3
    that saves a node's 资产 page gets a "请刷新" message, so nothing is lost
    or duplicated.
- **Rolling back from custom.4 to custom.3:** change the image in place. No
  restore is needed.
  - custom.3 reads every node's purposes, notes and services normally, and
    shows no recovery.
  - The project and payment rows (`asset:recv:`, `asset:pay:`) stay untouched.
  - A recovery entered in custom.3 meanwhile becomes an extra project when
    custom.4 runs again.
  - Collection reminders and summaries stop while rolled back.
  - Rolling back to custom.2 or official v1.6.0 works the same way. The fork
    rows are ignored there.

- `v1.6.0-custom.4` → `v1.6.0-custom.5` (资源分析, Phase 8) is a drop-in
  image change:
  - The schema stays 15, and nothing migrates.
  - The new page reads the history the hub already keeps. A 90-day analysis
    needs 数据 → 历史保留 of at least 90 days; with the default 30, the page
    says so.
  - Analysis settings are one new `setting` row (`analysis_config`).
  - Nodes priced 0 are **not** reclassified. Those still shown as 未填成本 are
    confirmed with 「确认免费」 in the asset table, or on the node's 计费 tab.
- **Rolling back from custom.5 to custom.4:** change the image in place.
  custom.4 ignores `analysis_config`, and reads any 免费 confirmation made in
  custom.5, which uses the same flag custom.4 has. Earlier versions behave as
  described above.

- `v1.6.0-custom.5` → `v1.6.0-custom.6` (网络分析, Phase 9) is a drop-in image
  change:
  - The schema stays 15, and nothing migrates.
  - The page reads the existing probe results. 7-day statistics come from
    single results, kept a week; 30 and 90 days come from the hourly tier
    (数据 → 历史保留).
  - New `setting` rows: `network_config` (peak window, thresholds) and
    `network_probe_log` (when each probe's target or interval changed, from
    now on).
  - Probes, intervals and agents are untouched.
- **Rolling back from custom.6 to custom.5:** change the image in place.
  custom.5 ignores the two rows.
  - A probe target edited while rolled back is not logged by custom.5.
    custom.6 detects the mismatch when it runs again, and starts that probe's
    series from that moment.

- `v1.6.0-custom.6` → `v1.6.0-custom.7` (巡检报告, Phase 10) is a drop-in
  image change:
  - The schema stays 15, and nothing migrates.
  - **Nothing is sent after the upgrade.** Daily and weekly reports and
    anomaly alerts are all off until switched on in 巡检报告 → 设置.
  - Reports and alerts go only to the channels under 通知. Check 设置 → 时区
    first: reports run at their local time in the hub's zone (UTC when unset,
    as for the collection summary).
  - **Channels per kind:** 巡检报告 → 设置 → 通知渠道 has a row each for
    每日报告, 每周报告, 异常告警和提醒 and 恢复通知, with Telegram and Webhook
    ticked by default. To use Telegram as the primary channel, untick
    Webhook in the rows you want on Telegram only; switching later to WeChat
    is the same change, with no restart or release. The offline, traffic,
    expiry and collection notifications keep going to every configured
    channel, as before.
  - Use 预览 to see a report without sending it (each channel's text is shown
    with its size), then 发送测试, which goes to the channels ticked for that
    report. Telegram receives plain text (no Markdown or HTML). The WeChat
    webhook receives the event values `report_daily`, `report_weekly` and
    `anomaly` through its existing template, as plain text.
  - A definite delivery failure is retried once after 15 minutes on that
    channel only (设置 → 发送失败时自动重试一次); a timeout is marked
    「结果不确定」 and not retried.
  - New `setting` rows: `inspect_config`, `inspect_state`, `inspect_alerts`,
    `inspect_retry`, `inspect:report:*` and `inspect:alert:*`, bounded by
    retention (well under 1 MB at the defaults).
  - The heatmap's default colours change to green → yellow → orange → red.
    The former blue is one of the four choices, kept per browser.
- **Rolling back from custom.7 to custom.6:** change the image in place.
  - custom.6 ignores the new rows and does not expose them. Reports and
    alerts stop while rolled back.
  - On return, settings and stored reports are as they were. Missed reports
    are not sent in arrears.
  - An alert left open is re-evaluated: it recovers, or stays active with no
    duplicate notice.
- `v1.6.0-custom.7` → `v1.6.0-custom.8` (暴露面监控, Phase 11) is a drop-in
  image change, with the same schema (15):
  - Nothing changes for nodes until an agent that supports exposure
    collection reports with collection switched on, locally. Official Linux
    agents read 不支持, the bundled Windows agent before 1.3.0.2 likewise.
  - Notices are off by default; the first complete collection of each node
    becomes a baseline to review, without a notice.
  - New `setting` rows: `exposure:node:<id>`, `exposure:log:*`,
    `exposure_config`, `exposure_outbox`, and `asset:svc:<id>` for service
    details. `inspect_config` is not changed: exposure notices choose their
    channels in `exposure_config`.
  - The bundled Windows agent and `custom-linux-agent.pin` depend on what is
    released and pinned for custom.8; see its release notes.
- **Rolling back from custom.8 to custom.7:** change the image in place.
  - custom.7 ignores the new rows. Service details are not shown and are
    kept; the asset records themselves are unchanged and custom.7 reads them.
  - Agents keep reporting metrics: an agent sends exposure messages only to a
    hub that announces it reads them, and custom.7 does not.
  - 巡检报告 settings are untouched by custom.8 and read by custom.7 as
    they were. An exposure notice whose one retry is still queued in
    `inspect_retry` (at most 15 minutes old) is retried by custom.7 through
    the alert channels, and custom.7 then rewrites that one change row in its
    own shape: the change keeps its time and kind but loses its endpoint
    details in the history. Roll back outside such a window, or accept it.
  - On return, each node's baseline and history are as they were; the
    agents' next collections continue them (an older run's messages are
    refused, newer ones taken). Changes during the rollback are confirmed
    afresh, never notified twice.

- `v1.6.0-custom.8` → `v1.6.0-custom.9` (agent editions, Phase 11.1) is a
  drop-in image change, with the same schema (15):
  - Nothing changes on any node because the hub is upgraded. The install
    dialog and the update page gain the Linux 增强版 tab; commands are text
    you copy and run on a machine.
  - Fresh Windows installs from custom.9 have exposure collection on;
    existing Windows nodes keep their setting through every update.
  - The relay pins custom Linux 1.3.0.2 (see the release notes).
  - No new `setting` row. The preferred tab for new nodes is kept in the
    browser only.
- **Rolling back from custom.9 to custom.8:** change the image in place.
  Nodes are unaffected; custom.8's update page shows its own two cards again.
  An exposure history row custom.9 wrote for an edition switch reads in
  custom.8 as a 采集关闭/开启 record.

- `v1.6.0-custom.9` → `v1.6.0-custom.10` (one-command 增强版 installation,
  Phase 11.1.1) is a drop-in image change, with the same schema (15) and the
  same pinned agents (custom Linux 1.3.0.2, Windows 1.3.0.2):
  - The 「Linux 增强版」 tab shows an installation command instead of a data
    line; it serves the bundled bootstrap at `/agent/custom/bootstrap.sh`.
    Nothing changes on any node because the hub is upgraded.
  - No new `setting` row.
- **Rolling back from custom.10 to custom.9:** change the image in place.
  Nodes are unaffected; custom.9 shows the data line again.

- `v1.6.0-custom.10` → `v1.6.0-custom.11` (one-command 增强版 installation
  without OpenSSL 3, Phase 11.1.2) is a drop-in image change, with the same
  schema (15) and the same pinned agents (custom Linux 1.3.0.2, Windows
  1.3.0.2):
  - The 「Linux 增强版」 command runs `/agent/custom/oneclick.sh`, rendered
    with the pinned release, and installs the pinned version from either
    source. `/agent/custom/bootstrap.sh` is still served for commands copied
    from custom.10. Nothing changes on any node because the hub is upgraded.
  - No new `setting` row.
- **Rolling back from custom.11 to custom.10:** change the image in place.
  Nodes are unaffected; custom.10's command needs OpenSSL 3 on the node
  again.

- `v1.6.0-custom.11` → `v1.6.0-custom.12` (外部接入, Phase 12) is a drop-in
  image change, with the same schema (15) and the same pinned agents (custom
  Linux 1.3.0.2, Windows 1.3.0.2):
  - **Nothing new is reachable**: without `--ai-listen` there is no AI port,
    and the integration is switched off until 外部接入 → 启用. The 外部接入
    page appears in the panel.
  - Turning AI access on is a separate, deliberate procedure: `custom/AI.md`,
    "部署方式".
  - From now on, back up the volume with `--exclude ./monitor-ai.state`, and
    restore with `rm -f /data/monitor-ai.state` (§1 and §4 above). A
    whole-machine snapshot rollback needs 全部作废 afterwards
    (`custom/AI.md`).
  - New `setting` rows, written only once the integration is used:
    `ai_config`, `ai_state`, `ai:cred:*`, `ai:audit:*`, `ai:stats`.
- **Rolling back from custom.12 to custom.11:** change the image in place,
  after removing any `--ai-*` options and the 28082 port line (custom.11
  refuses unknown options). Nodes are unaffected; the `ai*` rows stay inert.

- `v1.6.0-custom.12` → `v1.6.0-custom.13` (外部接入 without network
  assumptions, the public-exposure review) is a drop-in image change, with
  the same schema (15), the same options and the same pinned agents:
  - Without `--ai-listen` nothing changes.
  - With it, a wildcard address no longer needs `--ai-allow-peer` (it stays
    available as an option). Credentials issued by custom.12 keep custom.12's
    boundary until confirmed on 外部接入 (`custom/AI.md`, "从 custom.12
    升级"): with your current flags unchanged they keep working.
  - The firewall example moved to `custom/examples/ai-firewall/` and now
    needs `AI_IFACE` set explicitly. Copies already installed on a host are
    not affected by the move.
  - No new `setting` row; credentials gain a `model` field that custom.12
    ignores.
  - AI stays off by default: no AI port without `--ai-listen`, and every AI
    request answers `503` until 外部接入 → 启用.
  - **Exposure to the Internet** is reviewed only for an **HTTPS reverse
    proxy** in front of the AI port, under the conditions in
    `custom/AI.md`, "公网暴露评审". Do not publish the AI port directly to the
    Internet over plain HTTP: the token would cross the network in the clear
    and a slow-client flood from many addresses can deny the AI listener.
  - Behind a reverse proxy every client shares the proxy's address on the
    hub, and with it one 32-connection limit and one unknown-token lockout;
    per-client limits belong in the proxy.
  - Configure clients with `Authorization: Bearer mai_…`. A bare `mai_…`
    value is accepted only for clients that cannot add the scheme.
- **Rolling back from custom.13 to custom.12:** change the image in place.
  custom.12 needs `--ai-allow-peer` on a wildcard `--ai-listen` (without it,
  only its AI listener stays off). Credentials issued or confirmed by
  custom.13 keep working on custom.12.
- `v1.6.0-custom.13` → `v1.6.1-custom.1` (new upstream baseline v1.6.1) is a
  drop-in image change:
  - Upstream v1.6.1 changes no hub source: dependency updates (`serde_json`
    1.0.157 with RUSTSEC-2026-0649, -0650 and -0659 fixed; `rusqlite` 0.44
    with SQLite 3.55.0), the Rust 1.100.1 toolchain, and `install.sh` and
    `install-hub.sh` for containers without CAP_SYS_ADMIN.
  - The schema stays 15; nothing migrates. The database file format is
    unchanged, so custom.13 opens a volume custom.1 has written, and restores
    its panel backups (tested both ways with the published custom.13 image,
    `scripts/custom-release-upgrade-test.sh`).
  - Options, `setting` rows, AI credentials and the 外部接入 behaviour are
    custom.13's. Credentials keep working across the upgrade and the rollback.
  - The hub bundles Windows agent 1.3.1.1 and relays Linux 增强版 1.3.1.1
    (both upstream agent v1.3.1). Nodes keep their agent until updated from
    the update page; 1.3.0.2 agents keep working.
- **Rolling back from v1.6.1-custom.1 to v1.6.0-custom.13:** change the image
  in place. No data change is needed. A panel backup taken on v1.6.1-custom.1
  restores on custom.13 (voiding AI credentials, as every restore does).
- `v1.6.1-custom.1` → `v1.6.1-custom.2` (exposure UX v2) is a drop-in image
  change. Back up first (§1).
  - Same upstream base, schema 15, no migration. The one new `setting` row is
    `exposure_view` (display preferences). Notification settings
    (`exposure_config`), baselines, notes, required flags and history are
    kept as they are.
  - Notices change for additional and cross-network bindings only
    (`custom/EXPOSURE.md`, "Exposure UX v2"), under the existing switches.
  - Same bundled and relayed agents; nothing to do on the nodes.
- **Rolling back from v1.6.1-custom.2 to v1.6.1-custom.1:** change the image
  in place. custom.1 reads everything custom.2 writes and ignores
  `exposure_view`; display preferences return on re-upgrade. Tested both ways
  in custom-build (`scripts/custom-release-upgrade-test.sh`) and with seeded
  exposure data.

## Image visibility (first release only)

GHCR creates a new package as **private**. After the first publish, the owner
makes it public once:
<https://github.com/users/AlanWalkBill123/packages/container/monitor/settings>
→ Change visibility → Public.

Until then, `docker compose pull` needs `docker login ghcr.io`.
