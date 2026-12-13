# Monitor Enhanced · Hub

[简体中文](README.md) | **English**

An unofficial, enhanced fork of [monitor-probe/monitor](https://github.com/monitor-probe/monitor).
It adds the following to the official hub:
- VPS asset and renewal management;
- cost recovery tracking;
- resource and network analysis;
- automated inspections;
- listening-port visibility;
- native Windows agent support;
- read-only external access for AI assistants and scripts.

This repository is not affiliated with or endorsed by the upstream project or its author. Please report
issues here, not upstream.

## Relationship to upstream

- **Upstream:** [monitor-probe/monitor](https://github.com/monitor-probe/monitor) (hub) and
  [monitor-probe/agent](https://github.com/monitor-probe/agent) (Linux agent), by stqfdyr, MIT licensed.
  Upstream documentation: [monitor-document.pages.dev](https://monitor-document.pages.dev).
  Theme gallery: [monitor-themes.pages.dev](https://monitor-themes.pages.dev).
- **Built on official releases.** Every enhanced release is based on one upstream release:
  - the Cargo version stays upstream's;
  - the database schema is upstream's;
  - fork data lives in the existing `setting` table.
- **Drop-in replacement.** The enhanced image keeps the official image's port, user, volume, flags and
  database. You can switch to it in place, and roll back to the official image of the same upstream
  version.
- **Companion agents** are published from [AlanWalkBill123/agent](https://github.com/AlanWalkBill123/agent):
  a native Windows agent and an optional Linux enhanced edition. The official Linux agent is never
  rebuilt or republished.

## Current versions

| Item | Version |
|---|---|
| Upstream baseline | [monitor-probe/monitor v1.6.1](https://github.com/monitor-probe/monitor/releases/tag/v1.6.1) (`0d55ea2`, recorded in [`custom/UPSTREAM`](custom/UPSTREAM)) |
| Current enhanced release | [`custom-v1.6.1.1`](https://github.com/AlanWalkBill123/monitor/releases/tag/custom-v1.6.1.1), image `ghcr.io/alanwalkbill123/monitor:v1.6.1-custom.1` (amd64, arm64) |
| Bundled Windows agent | [`custom-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.1.1) |
| Relayed Linux enhanced agent | [`custom-linux-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.1.1) |

All versions are on the [Releases](https://github.com/AlanWalkBill123/monitor/releases) page, and the
notes for each are in [`custom/notes/`](custom/notes/).

## Enhancements

The Verified column uses two values:
- **Production:** accepted in the maintainer's production deployment.
- **CI:** verified only in automated tests and development environments.

| Feature | What it does | Since | Verified |
|---|---|---|---|
| Overview and renewals | An overview page as the admin landing page, with a renewal list and a one-click "renewed" action. "Expiring" and "expired" are separate filters. Automatic expiry extension of online nodes can be switched off, and the daily expiry digest lists overdue nodes | custom.1 | Production |
| Windows support | One-line PowerShell install, update and uninstall commands from the panel. The hub bundles and verifies a native Windows agent | custom.2 | Production |
| Asset management | Purpose, keep-or-drop decision, notes and a service list for each VPS | custom.3 | Production |
| Currency and cost | A single base currency with Frankfurter exchange rates, cost totals and a cash-flow calendar | custom.4 | Production |
| Cost recovery | Several recovery projects per VPS, recorded payments and collection reminders | custom.4 | Production |
| Resource utilization | Conclusions such as idle or constrained, drawn from the history the hub already stores | custom.5 | Production |
| Network quality | Latency, TCP connection failure rate (not packet loss) and stability per target, from upstream's existing TCP probe results | custom.6 | Production |
| Automated inspections | Daily and weekly reports and sustained-anomaly notifications. They are sent through the existing Telegram and Webhook channels and are off by default | custom.7 | Production |
| Listening-port visibility | Shows the listening TCP and bound UDP ports on nodes that opted in, with changes tracked against an accepted baseline. These are local observations only, with no external scanning | custom.8 | Production |
| Agent editions and install | Separate install and update tabs for Linux (official), Linux enhanced and Windows. The enhanced edition installs with one command that needs no OpenSSL | custom.9–11 | Production |
| External access (AI) | Read-only REST API, OpenAPI and remote MCP on a separate listener that is off by default | custom.12–13 | CI; Grok Bot verified in production with real traffic |
| Independent credentials and data permissions | Each credential has its own protocols, nodes (all, a list or groups), data scopes, rate limit and expiry. Credentials can be revoked and rotated, and every use is in an access log. Sensitive scopes are opt-in | custom.12–13 | CI |
| Deployment flexibility | External access listens on any address and needs no particular VPN, firewall or reverse proxy. The hub handles authentication, permissions, limits and logging; network exposure is the operator's choice | custom.13 | CI |

Feature documentation: [assets](custom/ASSETS.md) · [resource analysis](custom/ANALYSIS.md) ·
[network analysis](custom/NETWORK.md) · [inspections](custom/INSPECT.md) ·
[listening ports](custom/EXPOSURE.md) · [external access](custom/AI.md)

## Upstream versus enhanced

This comparison was checked against the upstream v1.6.1 source, not assumed.

| Area | Upstream v1.6.1 | Enhanced |
|---|---|---|
| Real-time monitoring, history, public status page, themes | ✓ | Unchanged |
| Node expiry date, price, currency, billing cycle, traffic quota | ✓ | Unchanged |
| Offline, traffic, expiry and login notifications (Telegram / Webhook) | ✓ | Unchanged; the enhancements reuse these channels |
| "Expiring" filter | ✓, includes expired nodes | Split into "expiring" and "expired" |
| Automatic expiry extension for online nodes | Always on | On by default, can be switched off |
| Renewal | A renew button in the node editor | Also a renewal list and a one-click "renewed" action on the overview |
| TCP latency probes and charts | ✓ | Unchanged; plus a network analysis page |
| CPU, memory, disk and network charts per node | ✓ | Unchanged; plus a resource analysis page |
| Backup and restore, GitHub sign-in, emergency password | ✓ | Unchanged; restoring a backup voids external-access credentials |
| Base currency and exchange-rate conversion | — | ✓ |
| VPS assets, cost recovery, payments | — | ✓ |
| Automated inspection reports | — | ✓ |
| Listening-port visibility | — | ✓ (requires the Windows agent or the Linux enhanced edition) |
| Read-only third-party credentials, REST / MCP | — (the admin API takes signed-in sessions only) | ✓ |
| Agent platforms | Linux (x86_64, aarch64) | Also Windows x86-64, and an optional Linux enhanced edition |
| Agent install commands | Linux `install.sh` | Also Windows PowerShell and Linux enhanced commands |

## External access and AI integrations

External access is a read-only, separate listener:
- It exists only with the `--ai-listen` flag. It is off by default, and must also be enabled in the panel.
- Every request needs a credential, accepted only in the `Authorization` header.

Integration status:
- **Verified in production:** Grok Bot (static-token MCP through an HTTPS reverse proxy, real traffic).
- **Verified (development and CI):**
  - Claude Code (remote MCP, all nine tools called successfully);
  - the official MCP Python SDK;
  - access through an HTTPS reverse proxy, with nginx and Caddy.
- **Not verified:**
  - The xAI API's remote MCP tool and the Grok app.
  - The Codex and Grok command-line clients, and other MCP clients.
- **OAuth is not supported.** Assistants that require OAuth (such as ChatGPT connectors) cannot connect
  today. OAuth will be considered when there is an actual requirement.
- **Public access is accepted only through an HTTPS reverse proxy.** Any HTTPS reverse proxy or network
  design will do. Exposing the plain-HTTP port directly to the Internet is not safe, and did not pass this
  project's public-exposure review.

See [`custom/AI.md`](custom/AI.md) for deployment scenarios, scopes, limits and the review results.

## Supported platforms

| Component | Platform | Notes |
|---|---|---|
| Hub image | Linux amd64, arm64 (Docker / Compose) | The documented and tested deployment. arm64 is tested only on GitHub's native arm64 runners |
| Hub binaries | `x86_64` / `aarch64` musl, statically linked | Attached to every release, with `sha256sums.txt` |
| Official Linux agent | Linux, as supported upstream | Unchanged; relayed by the hub after its signature check |
| Windows agent | Windows 10 / Windows Server 2016 and later, 64-bit | CI tests on Windows Server 2025. Production-verified on a Windows VPS under VMware. Server 2016/2019 and client Windows are not tested in CI |
| Linux enhanced agent | x86_64, aarch64; systemd and OpenRC | Systems covered by CI: see the [agent repository](https://github.com/AlanWalkBill123/agent/blob/custom/README.en.md) |

The admin panel is in Simplified Chinese only, as upstream's is.

## Installation and upgrade

> The repository's `install-hub.sh` is upstream's own file and installs the **official** hub. Use the
> container image below for the enhanced hub.

**New deployment:** follow the [upstream documentation](https://monitor-document.pages.dev) for Docker
Compose (first sign-in, `--site`, reverse proxy), using the enhanced image:

```yaml
services:
  monitor:
    image: ghcr.io/alanwalkbill123/monitor:v1.6.1-custom.1
    ports:
      - "28080:28080"
    volumes:
      - monitor-data:/data
volumes:
  monitor-data:
```

**Upgrade from official v1.6.1 or v1.6.0, or between enhanced releases:**
1. Back up in the panel (数据 → 备份), and back up the volume.
2. Change only the `image:` line.
3. Run:
   ```sh
   docker compose pull monitor && docker compose up -d monitor
   ```

**Roll back:** put the previous `image:` line back, for example the previous enhanced release
`v1.6.0-custom.13`. On an official image:
- the enhanced features are unavailable; their data is kept but not read;
- the expiry dates of online nodes are extended automatically again.

Each release's notes list its own upgrade and rollback points.

Full procedure: [`custom/DEPLOYMENT.md`](custom/DEPLOYMENT.md). Copy agent install commands from the
panel. For agent details, see the [agent repository](https://github.com/AlanWalkBill123/agent/blob/custom/README.en.md).

## Documentation

| Document | Contents |
|---|---|
| [`custom/DEPLOYMENT.md`](custom/DEPLOYMENT.md) | Upgrade, verification, rollback, per-release migration notes |
| [`custom/AI.md`](custom/AI.md) | External access: credentials, scopes, deployment scenarios, public-exposure review |
| [`custom/HANDOVER.md`](custom/HANDOVER.md) | Project status, open issues, maintenance schedule |
| [`custom/QUICKSTART.md`](custom/QUICKSTART.md) | One-page maintenance reference |
| [`custom/MAINTENANCE.md`](custom/MAINTENANCE.md) | Branches, versions, upstream sync, conflicts, hub and agent coordination |
| [`custom/RELEASE.md`](custom/RELEASE.md) | CI and release process |
| [`custom/notes/`](custom/notes/) | Release notes |

## Branch and release conventions

| Branch | Purpose |
|---|---|
| `main` | Clean mirror of upstream releases; fast-forward only, never committed to |
| `custom` | Default branch: enhanced development and releases |
| `feat/*`, `fix/*` | Features and fixes, fast-forwarded into `custom` after CI passes |
| `sync/<tag>-<sha>` | Upstream integration candidates created by the sync workflow |

Release rules:
- Tag `custom-vX.Y.Z.N` matches image `vX.Y.Z-custom.N`. `X.Y.Z` is the upstream version; `N` restarts at
  1 on each new upstream baseline.
- Releases are manual only. The `custom-release` workflow reruns all tests, then waits for approval in
  the protected `release` environment.
- No `latest` tag is published, and published tags and images are never rewritten.
- There is no force-pushing. Upstream's release workflow stays disabled in this fork.

## Upstream synchronization and maintenance

`custom-upstream-sync` checks every day for a new upstream release. When it finds one, it:
1. merges the release into a `sync/…` branch;
2. runs the full test suite there;
3. reports the result as a commit status and a run summary.

It never merges into `custom`, releases or deploys. Conflicts and upstream workflow changes need a
person. Merging and releasing always need manual approval.

Procedures: [`custom/MAINTENANCE.md`](custom/MAINTENANCE.md). Routine schedule:
[`custom/HANDOVER.md`](custom/HANDOVER.md).

## Known limitations

- The fork is based on upstream v1.6.1. A new upstream release reaches this fork only after its sync
  passes the tests and a release is approved.
- The automated sync stops when upstream changes its workflows or a merge conflicts; such releases are
  integrated by hand (as v1.6.1 and v1.3.1 were).
- External access:
  - no OAuth;
  - the xAI API is not verified;
  - public exposure only through an HTTPS reverse proxy;
  - it shares the hub's process, so a crash interrupts monitoring until the container restarts.
- Listening ports are local observations. They prove neither public reachability nor unreachability.
  The official Linux agent does not collect them.
- The Windows agent is not verified on Windows Server 2016/2019, client Windows, physical machines, or
  hypervisors other than Hyper-V (CI) and VMware (production).
- The admin panel is Chinese only.

## License and acknowledgements

- Released under the [MIT License](LICENSE), keeping upstream's copyright notice (Copyright (c) 2026
  stqfdyr).
- Thanks to the [monitor-probe](https://github.com/monitor-probe) project and its author, stqfdyr, for
  the hub, the agent, the documentation site and the themes.
- Parts of the Windows agent's collector are adapted from
  [monitor-agent-win](https://github.com/Yeqingky/monitor-agent-win) (MIT). See the agent repository's
  [THIRD_PARTY_NOTICES.md](https://github.com/AlanWalkBill123/agent/blob/custom/THIRD_PARTY_NOTICES.md).
- Exchange rates are provided by [Frankfurter](https://frankfurter.dev).
