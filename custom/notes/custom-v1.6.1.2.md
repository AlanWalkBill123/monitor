Enhanced Monitor Hub on upstream **monitor-probe/monitor v1.6.1**: 暴露面监控 reworked for many nodes (exposure UX v2). Hub only; the bundled and relayed agents are the same as in custom-v1.6.1.1.

## Exposure monitoring

- **Overview leads with what needs a look:** coverage, complete collections, unexpected endpoints, missing required endpoints, baselines to review and collection problems; nodes sorted by those, with filters (name, group, system, collection state, concern). Nodes without collection are listed apart, never as "0 ports".
- **A node in three tabs:** 当前观测, 预期基线, 变化记录, with the collection diagnostics folded under the header and missing required endpoints on a banner.
- **Sections:** 需要关注, 待确认与临时端点, 业务与敏感服务, 内网与组网, and, folded, 常见系统服务, 链路本地 and 仅本机. 全部原始端点 lists every raw endpoint.
- **IPv4 / IPv6:** every row says IPv4, IPv6 or IPv4 + IPv6 (the observed socket family, not reachability). Compatible bindings (same protocol, port, scope and suggested service) share one row that expands to each raw endpoint; an unexpected member keeps the row under 需要关注 and is named.
- **Service suggestions** by system, protocol, port and address (SSH, DNS stub, Chrony, DHCP, STUN, RPC, NetBIOS, SMB, RDP, …), always marked 推测 or 候选; never an observed process, never trust.
- **Batch baseline edits:** select by row, group or category; 标为必需, 取消必需, 应用推荐备注 (never over an existing note unless chosen), 移出基线, 接受为预期 (optionally with the suggested names), each previewing every raw endpoint affected. Whole or nothing: a baseline changed since the page loaded applies nothing (409).
- **History** in pages, with repetitive low-value changes (an endpoint coming and going, loopback-only appearances) folded into one expandable entry with counts and every original row; new listeners, broadenings, rebindings, required endpoints and anything notified stay on their own. Nothing stored is changed or deleted.
- **Display preferences** (显示偏好), all on by default and display only.
- **Phones:** endpoint tables keep protocol and port, IPv4 / IPv6, the baseline status and 必需 in view without sideways scrolling; scope, identification, notes and other details move to a line under the endpoint.

## Behaviour change

- **A new IPv6 listener beside an expected IPv4 one** (0.0.0.0:443, then [::]:443), and a binding added beside one still present (a second interface's NetBIOS), are now judged as new endpoints and notified under 新的非本机 TCP 监听 / 新的持久 UDP 绑定. custom-v1.6.1.1 recorded them as 绑定地址变化 without a notice.
- **A binding that moved to another network** (overlay → LAN, public → LAN) is likewise judged as new. 绑定地址变化, recorded only, is now kept for equivalent replacements (LAN → LAN, overlay → overlay, public → public) and narrowings from the wildcard; moves to a wider scope stay 绑定范围扩大. A required endpoint lost in any replacement is reported as before. Full table: `custom/EXPOSURE.md`.
- Counts gain `attention` (shown in the panel): unexpected endpoints including ephemeral-range UDP that stayed through four collections, which `unexpected` leaves out as before.

## External access (AI)

Additive only: `address_family`, `service_hint` (port-based, `basis: "port"`) on listeners and missing required endpoints, `unexpected_ephemeral` and `attention` in counts. Scopes, node grants and address redaction unchanged; read-only.

## Unchanged

- Schema 15; no migration. New setting row `exposure_view` only.
- Agents and protocol; collection stays switched on only on the node. No process identification (see `custom/EXPOSURE.md` for why).
- Notification settings and their defaults; existing baselines, notes, required flags, review marks and history.

## Upgrade and rollback

- **Upgrade:** a drop-in image change from custom-v1.6.1.1; back up first.
- **Roll back to custom-v1.6.1.1:** change the image in place. It reads everything this release writes (baseline edits and notes, history) and ignores `exposure_view`; display preferences return when upgrading again.

## Tested

- **custom-ci:** Rust and panel checks (363 Rust tests, among them one per binding-replacement case, IPv4/IPv6, loopback policy, history folding, whole-or-nothing batches and display preferences; the panel's grouping and section tests); the lifecycle and the one-command matrix, unchanged.
- **custom-build:** amd64 and arm64 images and their container tests; **custom-v1.6.1.1 to this release and back** on one volume (`scripts/custom-release-upgrade-test.sh`).
- **custom-windows-e2e:** the bundled Windows agent 1.3.1.1 against this hub.
- **Exposure data both ways:** custom-v1.6.1.1 on a database written by this release reads its baselines, required flags, notes from batch edits and history, and ignores `exposure_view`; upgrading again keeps the display preferences (seeded scenarios through the agent protocol, loopback only).
- **Resources** (musl builds, same seeded data): memory and response times unchanged within noise; binary +49 kB.
- Not run on real nodes; agents unchanged.
