First release of the enhanced Monitor Hub, based on upstream **monitor-probe/monitor v1.6.0**.

The hub ships only. There is no agent in this release.

## Upstream functionality (unchanged)

Everything in official v1.6.0 works as before:
- monitoring, history and alerts
- the public status page and its themes (not modified)
- the database: schema 15, no migration
- the Linux install script, and the official Linux agent relayed only after its Ed25519 signature check

The hub reports version `1.6.0`, so its 更新 page compares against upstream.

## Enhancements in this fork

- **总览 dashboard**, now the admin landing page (`/admin/overview`):
  - node counts and online rate
  - expiring and expired counts
  - abnormal nodes: offline, or traffic at its threshold
  - a renewal list, overdue nodes first
- **Quick 已续费**:
  - It shows the current and the new expiry date before saving.
  - It adds one billing cycle, with the same calculation and API as the node form's 续期.
  - It guards against stale tabs and repeated clicks.
- **已过期 filter** in the node list. 即将到期 now covers only nodes that have not expired yet. Its window is still 通知 → 到期提醒 (`notify_expiry`).
- **自动顺延 switch** (设置 → 在线节点自动顺延到期时间). It is on by default, which is upstream behaviour. When off:
  - Online nodes past their expiry date keep that date until you renew them.
  - No 已自动续期 notice is sent.
- **Overdue nodes in the daily digest.** While auto-renew is off, the daily 到期提醒 lists overdue nodes, with days overdue, in a 已过期 section ahead of 即将到期. It is still one message, sent at the same time through the same channels. With auto-renew on, the digest is upstream's.

## Compatibility

- Tested against official Linux agent v1.3.0: connect, reconnect after upgrade and restart, and the signed agent relay.
- Tested as an upgrade from the official `ghcr.io/monitor-probe/monitor:1.6.0` image, using the same Docker Compose volume, environment and password.
- **ARM64.** The arm64 image ran the full container test on a native GitHub arm64 runner, the same test as amd64. It has not been tested on your own arm64 hardware.

## Upgrade (Docker Compose, from official v1.6.0)

1. Back up:
   - In the panel, 数据 → 备份. This gives a consistent copy while the hub runs.
   - Then, with the hub stopped, copy the whole volume:
     `docker run --rm -v <volume>:/data:ro -v "$PWD":/backup busybox tar -C /data -cf /backup/monitor-data.tar .`
2. Change only the image line:
   `image: ghcr.io/alanwalkbill123/monitor:v1.6.0-custom.1`
3. Run `docker compose pull monitor && docker compose up -d monitor`.
4. Check that you can sign in and land on 总览, that nodes, dates and settings are unchanged, and that agents are back online.
5. Optional: turn off 自动顺延 in 设置, and set 到期提醒 in 通知 (for example to 30 days).

## Rollback

- **In place:** put the previous image line back and run `docker compose up -d`. Official v1.6.0 opens the same database.
- **Exact pre-upgrade state:** stop the hub, restore the tar into the volume, run `chown -R 65534:65534`, and start the official image.
- **Any return to an official image restores upstream's automatic expiry extension.** Official images ignore the 自动顺延 switch. At their next quarter-hour pass, they move the expiry date of every online node that is past due and send 已自动续期. This also happens after restoring a backup: restoring data alone does not prevent it. To avoid it, renew or update those nodes' dates first, or keep the affected agents disconnected.
- Roll back in place only to the same upstream base, v1.6.0.

Full instructions: [`custom/DEPLOYMENT.md`](https://github.com/AlanWalkBill123/monitor/blob/custom/custom/DEPLOYMENT.md).

## Known limitations

- **已续费 race.** A manual edit of the same node, made in the milliseconds between the dashboard's final check and its save, can be overwritten.
- **Offline overdue nodes and the digest.** With auto-renew on, the digest omits offline overdue nodes, as upstream does.
- **No `latest` tag.** Deploy by version.
- **Windows.** A native Windows agent, with one-click install from the hub, is planned for a later release.
