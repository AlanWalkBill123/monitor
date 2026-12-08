Eighth enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds exposure monitoring (暴露面监控) and structured service details.

## Upstream functionality (unchanged)

- Same schema (15) as v1.6.0 and custom.1–7. No migration runs.
- The public status page, its charts, themes and the public node list are not modified; exposure data never reaches them.
- The official Linux agent, its route `/agent/{arch}`, its signature check and `install.sh` are unchanged. Official agents keep working and read 不支持 on the new page.
- Reporting and probe frequency are unchanged. Existing notifications, reports and alerts are unchanged.

## New in this release

- **暴露面监控 (`/admin/exposure`, admin only).** Which TCP ports listen and which UDP ports are bound on each node whose agent collects them, against a baseline you accept:
  - collection is switched on **on the node**, by its administrator (custom Linux agent edition, or Windows agent 1.3.0.2 or later); the hub cannot switch it on or change it;
  - local observation (本机监听), declared access (from the service list) and external reachability (not tested) are kept apart; no port scanning, no third-party service, no security score;
  - a change counts after **two independent collections**; only complete collections establish a disappearance; offline, disabled, stale, partial or failed collections are never read as closed;
  - the first complete collection is a baseline to review, without a notice; nothing enters the baseline unless you accept it;
  - **notices off by default**; when on: new non-loopback TCP listeners, persistent UDP bindings and broadened bindings; loopback changes and disappearances recorded only; required endpoints optionally; plain text to Telegram and the webhook (e.g. WeCom), with Phase 10's delivery records and one automatic retry;
  - bounded history (90 days, at most 20,000 rows).
- **Service details (资产管理 → 服务清单).** Per service, optionally: software, installation method, version and its source (installed package, verified running, declared, unknown), last check, image and digest, access method, an official or advisory link, importance. `latest` is not a version; a digest is not a version; versions not checked for 90 days are marked 待复核.
- **Custom Linux agent relay** at `/agent/custom/<file>`, for the release pinned in `custom-linux-agent.pin` only. Nodes verify every release themselves with the owner's key; see the agent's `custom/LINUX.md`.
- The update page leaves custom Linux edition nodes out of the official agent's upgrade command.

## Agents in this release

- **Bundled Windows agent:** [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2) (1.3.0.2), SHA-256 `49551acfa34be8fa5bd8fdec45fe270853e542442d9941c6ec4a4cd9b923bb2d`, built with provenance from agent commit `0f4a813`. Existing Windows nodes upgrade from the panel's Windows page; exposure collection stays off until an Administrator runs `install --exposure on`.
- **Relayed custom Linux edition:** [`custom-linux-v1.3.0.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.1), signed offline with the owner's key `c826f2eb00a37af9`. Pinned by its manifests' SHA-256 (x86_64 `4b0f9f11…59f`, aarch64 `ec0bc9e4…803`). The hub relays nothing else at `/agent/custom/<file>`, and nodes verify the signature themselves; a first switch also needs the key fingerprint from the owner's own record.
- Nodes on the official Linux agent are unaffected and need nothing.

## Upgrade and rollback

A drop-in image change; see `custom/DEPLOYMENT.md`. Rolling back to custom.7 keeps every new row unread and every existing setting readable.
