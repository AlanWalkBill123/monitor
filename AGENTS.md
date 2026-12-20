# Monitor Hub — enhanced fork: rules for AI agents and contributors

This repository is a **lightweight fork** of the upstream Monitor Hub
(`monitor-probe/monitor`). It tracks upstream closely. Every change must keep
future upstream merges cheap.

## Branches

| Branch | Purpose | Rules |
|---|---|---|
| `main` | Clean mirror of `upstream/main` | Fast-forward from upstream only. **Never commit fork changes here.** |
| `custom` | Enhanced version (default branch) | Receives reviewed merges only. Never force-push. |
| `feat/*`, `fix/*`, `sync/*` | Temporary work and upstream-integration branches | Merge into `custom` after tests pass. |

Upstream sync is a **merge** of an upstream tag into a `sync/<tag>` branch, which
is tested and then merged into `custom`. Do not rebase `custom` and do not
overwrite it automatically.

## Start here (every session)

1. Read `custom/MAINTENANCE.md`; `custom/QUICKSTART.md` is the one-page version.
2. Get up to date and check the baseline:
   `git fetch origin && git switch custom && git pull --ff-only && cat custom/UPSTREAM`
3. Work on a `feat/*` or `fix/*` branch. Never commit on `main`, and never
   force-push.
4. Before merging into `custom`, check CI on the pushed branch:
   - custom-ci (automatic)
   - custom-build and custom-windows-e2e (dispatch them) where containers or
     Windows are affected
5. Releases go only through `custom-release` and the owner's approval.

Upstream releases are integrated by `custom-upstream-sync.yml` on `sync/*`
branches; see MAINTENANCE.md. Merge such a branch only after its tests pass,
and keep upstream history (`--no-ff` merges, no squash or rebase).

## Scope of the fork

Only these features exist on top of upstream:

1. **Expired filter (`已过期`).** It sits beside the upstream `即将到期` filter,
   and the two filters do not overlap.
2. **Admin dashboard (`总览`, `/admin/overview`).** It is the default admin page
   and shows counts, abnormal nodes, renewal reminders, and a quick `已续费`
   action.
3. **Auto-renew switch.** The setting is `auto_renew` (`on`/`off`, empty means
   on, matching upstream). It controls whether online nodes have their expiry
   date rolled forward automatically.
4. **Windows agent support.** `/install.ps1` and `/agent/windows/x86_64` serve
   the agent named in `windows-agent.pin` (`src/windows_install.rs`,
   `scripts/windows-agent.sh`, `custom/build_windows_agent.rs`). The panel
   offers Windows install, update and uninstall commands (`lib/windows.ts`,
   `pages/Windows.tsx`). Windows nodes are told apart by `os` starting with
   "Windows".
5. **Asset management (`资产管理`, `/admin/assets`).** Purposes, importance,
   advisory renewal intention, provider, service list and private notes per
   node (`setting` rows `asset:node:<id>`, `src/assets.rs`). Phase 7.1 added:
   - recovery projects (`asset:recv:<id>`) and confirmed payments
     (`asset:pay:<id>`), with 已收款, correction and undo (`src/recovery.rs`);
   - a base currency with manual rates, and optional automatic rates fetched
     by the hub from one fixed Frankfurter address (`src/finance.rs`);
   - 收款提醒 on 总览, and a daily collection summary through the existing
     notification channels;
   - a cash-flow calendar.

   Every route is admin-only, and nothing enters `NodeView`. Calculations are
   in `web-admin/src/lib/assets.ts`, loading in `lib/assetData.ts`. Design:
   `custom/ASSETS.md`. The future service inventory is design only:
   `custom/INVENTORY.md`.

6. **Resource analysis (`资源分析`, `/admin/analysis`).** Statistics over the
   stored `metric` and `metric_hour` rows, with nothing new collected or
   stored:
   - means, P95s and the stored peaks, at one resolution per range;
   - coverage against the requested window;
   - disk growth and network rates;
   - a weekday × hour heatmap in the hub's zone.

   Rule-based, configurable verdicts (`analysis_config`) use the Phase 7.1
   costs (`src/analysis.rs`, `web-admin/src/lib/analysis.ts`). The routes are
   admin-only, and the status page and its charts are unchanged. Design,
   semantics and limits: `custom/ANALYSIS.md`.

7. **Network analysis (`网络分析`, `/admin/network`).** Statistics over the
   stored TCP probe results (`ping_record`, `ping_hour`), one probe target at a
   time:
   - P50, P95, spread, failure rate, coverage and online time;
   - peak against off-peak in the hub's zone;
   - the window against the previous one, at one resolution;
   - a heatmap.

   Rule-based indicators (`network_config`) and asset context. Target and
   interval edits are logged by a small hook in `api::save_ping_task`
   (`network_probe_log`). The routes are admin-only, read-only towards the
   probes, and share the Phase 8 gate. Agents and probe behaviour are
   unchanged. Design, semantics and limits: `custom/NETWORK.md`.

8. **Automated inspection (`巡检报告`, `/admin/inspect`).** Daily and weekly
   reports and sustained-anomaly alerts, built from the Phase 7.1–9 data and
   rules and sent only through the configured notification channels
   (`src/inspect.rs`):
   - pending → active → recovered, with confirmation, cooldown and reminders;
     unknown (offline, missing data) is never recovery;
   - a persisted schedule in the hub's zone, with no backlog of missed
     reports;
   - bounded snapshots in `setting` rows (`inspect_*`, `inspect:`).
   - channels chosen per kind (daily, weekly, alerts, recovery) among those
     configured under 通知, each with its own plain-text limit; one
     automatic retry of definite failures (`inspect_retry`), never of
     uncertain ones. Upstream notifications keep their routing.

   Everything is off by default, and every route is admin-only. The panel's
   verdicts are ported to `src/verdict.rs` and held equal by
   `custom/fixtures/verdicts.json`. The shared heatmap has four palettes
   (`lib/palette.ts`). Design: `custom/INSPECT.md`.

9. **Exposure monitoring (`暴露面监控`, `/admin/exposure`, Phase 11).** The
   listening TCP and bound UDP endpoints that opted-in agents report
   (`exposure.snapshot` / `exposure.fresh`, `src/exposure.rs`), against an
   administrator-accepted baseline, with a bounded change history and optional
   notices through the Phase 10 channels and retry:
   - collection is switched on only on the node (custom Linux agent edition,
     Windows agent from 1.3.0.2); the hub can neither enable nor change it;
   - agent input is untrusted: parsed, bounded, ordered, bound to the node;
   - two independent collections confirm a change; only complete collections
     establish a disappearance; unknown is never closed;
   - local observation, declared access and external reachability are kept
     apart; no scanner, no score;
   - setting rows `exposure:*`, `exposure_config`, `exposure_outbox`;
   - structured service metadata beside the asset record (`asset:svc:<id>`);
   - `/agent/custom/<file>` relays the custom Linux edition pinned in
     `custom-linux-agent.pin`; the official agent route is untouched.
   - Phase 11.1: the install dialog and the update page have three tabs
     (Linux, Linux 增强版, Windows; `lib/editions.ts`, `pages/Editions.tsx`).
     A node's edition comes from its hello, never its version number. The
     增强版 tab shows one installation command (Phase 11.1.1, 11.1.2): it
     runs the hub's script rendered with the pinned release
     (`custom-linux-oneclick.sh`, hash-checked, no OpenSSL; it trusts the hub
     as `install.sh` does, an installed 增强版 agent verifies first), and
     keeps the owner's independent bootstrap with the data line under
     独立可信安装.
     The update commands never switch editions. Fresh Windows installs
     switch collection on; every other install and update keeps the node's
     setting.
   - Exposure UX v2: an action-first overview, node tabs (当前观测, 预期基线,
     变化记录), IPv4 / IPv6 labels and safe grouping, port-based service
     suggestions (`src/exposure/ident.rs`, never shown as observed), batch
     baseline edits guarded by the baseline revision (`if_rev`), a paged and
     folded history (`src/exposure/timeline.rs`), display preferences in
     `exposure_view` (display only). Panel: `pages/ExposureNode.tsx`,
     `lib/exposureGroups.ts`.

   Admin-only, off by default, nothing in `NodeView`. Design:
   `custom/EXPOSURE.md`; the edition and its trust chain: agent repository,
   `custom/LINUX.md`.

10. **External access (`外部接入`, `/admin/integrations`, Phase 12).** Read-only
    access for AI assistants and scripts on a second, optional listener
    (`--ai-listen`, off by default, any address, `src/ai/`):
    - its own minimal router: REST `/api/ai/v1/` (GET only), `/openapi.json`,
      MCP `/mcp` (`rmcp`); nothing of the main router is mounted there;
    - one grant-first query layer: nodes intersected before every aggregate,
      fields by scope, finance/addresses/notes opt-in, missing is `null`
      with a reason, no stored report text;
    - static `mai_` credentials (hash only) defined by protocols, nodes,
      scopes, expiry and rate, never by network position; credentials from
      before custom.13 keep custom.12's boundary until confirmed;
    - its own runtime and accept loop (`src/ai/serve.rs`): connection caps,
      head/body/time limits, lower thread priority; an optional
      `--ai-allow-peer` on the TCP peer; forwarded headers never read;
    - limits, an access log, deduplicated and rate-limited security
      notices; every restore voids every credential (`monitor-ai.state`,
      excluded from backups);
    - setting rows `ai_config`, `ai_state`, `ai:cred:`, `ai:audit:`,
      `ai:stats`; admin API `/api/ai-admin/*` on the main router only.

    Network exposure (firewalls, VPNs, proxies, TLS) is the operator's: the
    hub assumes none and configures none. OAuth is deferred until there is an actual
    requirement; do not implement it without the owner's decision. Design,
    deployment scenarios and the exposure review: `custom/AI.md`; optional
    examples (firewall rule, nginx, Caddy): `custom/examples/`.

Do not add unrelated features, refactors, dependency upgrades, or architecture
changes.

## Hard rules

- Keep fork code in **new files** where practical, for example
  `web-admin/src/pages/Dashboard.tsx` and `web-admin/src/lib/renewal.ts`. Edits
  to upstream files should be small and easy to re-apply after a conflict.
- Reuse upstream logic. Do not re-implement billing maths. `addMonths` and
  `cycleMonths` in `lib/format.ts` are the renewal calculation, and
  `PUT /api/nodes/{id}` is the write path.
- Do not change the database schema or `SCHEMA_VERSION`. Fork settings live in
  the existing key/value `setting` table. The version is one counter shared
  with upstream: a fork migration N would make fork databases skip upstream's
  own migration N. Per-node fork data uses `Db::node_records` /
  `put_node_record` with its own key prefix.
- The admin UI is Chinese-only, like upstream. There is no i18n framework, so do
  not add one.
- Keep the visual style: shadcn components and the existing colour tokens
  (`text-near`, `text-over`, `text-destructive`).
- Do not change the public status page or theme API without explicit owner
  approval.
- Do not modify the official Linux agent distribution or its Ed25519 signature
  check (`AGENT_SIGNING_KEY`, `relayable`, `/agent/{arch}`, `install.sh`).
- Do not weaken admin authorization, TLS verification, or signature or checksum
  verification.
- Do not add remote shell or remote command execution features. The hub
  never switches an agent's collection on, sends it commands, or updates it.
- Never put an agent signing key (private) anywhere in this repository, a
  workflow or the hub. The custom Linux edition's keys are the owner's,
  offline; the hub relays only what `custom-linux-agent.pin` names.
- Never commit secrets, tokens, production URLs, IP addresses, or private
  configuration.
- Never log or embed node tokens in URLs.

## GitHub Actions and releases

- The inherited upstream `release.yml` is **disabled** in this fork. Do not
  re-enable it.
- Fork workflows use their own filenames (`custom-*.yml`) and their own tag
  namespace (`custom-v*`). Never push upstream-style `v*` tags.
- Publishing a release, pushing a container image, or pushing a release tag
  requires explicit owner approval each time. Only `custom-release.yml`
  publishes. It runs on manual dispatch only, and its publish job is gated by
  the protected `release` environment. See `custom/RELEASE.md`.
- Fork documentation lives in `custom/`, because upstream git-ignores `docs/`.
  Deployment, upgrade and rollback are in `custom/DEPLOYMENT.md`.
- No production deployments from CI. Production credentials never go into
  GitHub Actions.
- Do not push to the upstream repositories. Do not force-push.

## Versioning

| Thing | Format | Example |
|---|---|---|
| `Cargo.toml` version | Unchanged upstream SemVer | `1.6.0` |
| Git release tag | `custom-v<upstream>.<n>` | `custom-v1.6.0.1` |
| Docker image tag | `v<upstream>-custom.<n>` | `v1.6.0-custom.1` |

## Local checks (same as CI)

```sh
./scripts/theme.sh
(cd web-admin && npm ci && npm run lint && npm test && npm run build)
cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Upstream source comments are detailed and explain *why*. Follow the same style
in fork code.
