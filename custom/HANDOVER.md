# Enhanced Monitor: project closeout and maintenance handover

As of **2026-12-13** both forks are in **maintenance mode**:
- no feature development is planned;
- changes are upstream integrations, bug fixes and compatibility fixes.

One feature was added since at the owner's request: Exposure UX v2 (hub custom-v1.6.1.2,
2026-12-22), hub only. It was accepted in production on 2026-12-22, and both forks are
back on the routine upstream maintenance cycle.

This page is the entry point. The procedures themselves stay in:
- `MAINTENANCE.md` (branches, sync, conflicts, hub and agent together);
- `QUICKSTART.md` (one page);
- `RELEASE.md`;
- `DEPLOYMENT.md`;
- the agent repository's `custom/MAINTENANCE.md`, `custom/LINUX.md` and `custom/KEY-CEREMONY.md`.

## 1. Released versions

| Component | Current release | Base |
|---|---|---|
| Hub | [`custom-v1.6.1.2`](https://github.com/AlanWalkBill123/monitor/releases/tag/custom-v1.6.1.2), image `ghcr.io/alanwalkbill123/monitor:v1.6.1-custom.2` (index `sha256:4b395adf…65c5`) | upstream hub v1.6.1 |
| Windows agent | [`custom-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.1.1), bundled in hub v1.6.1-custom.1 and .2 | upstream agent v1.3.1 |
| Linux enhanced agent | [`custom-linux-v1.3.1.1`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.1.1) (key `c826f2eb00a37af9`), pinned in hub v1.6.1-custom.1 and .2 | upstream agent v1.3.1 |
| Official Linux agent | upstream v1.3.1, unchanged, relayed by the hub | — |

Hub `custom-v1.6.1.1` (index `sha256:3c018dd8…91b8`) stays published and is the rollback target
for custom-v1.6.1.2: an in-place image change, same agents. The set before it (hub `custom-v1.6.0.13`,
agents `custom-v1.3.0.2` and `custom-linux-v1.3.0.2`, on upstream v1.6.0 / v1.3.0) stays published too. `main` in both forks mirrors the
upstream release tag (v1.6.1 / v1.3.1).

## 2. Completed phases and how they were verified

**Production** means accepted in the owner's production deployment. **CI** means verified by
automated tests and in development only.

| Phase | Content | Release | Verified |
|---|---|---|---|
| 1–2 | Dashboard, quick renewal, 已过期 filter, auto-renew switch, overdue digest; CI and release pipeline | hub custom.1 | Production |
| 3–6 | Native Windows agent; one-command Windows install, update and uninstall; upstream sync automation | agent custom-v1.3.0.1, hub custom.2 | Production (Windows on one VMware VPS); sync by simulation and fixtures only |
| 7, 7.1 | Asset management; base currency, recovery projects, payments, reminders, cash-flow calendar | hub custom.3, custom.4 | Production |
| 8 | Resource analysis | hub custom.5 | Production |
| 9 | Network analysis | hub custom.6 | Production |
| 10 | Automated inspection | hub custom.7 | Production |
| 11 | Exposure (listening-port) monitoring; Linux enhanced edition; Windows 1.3.0.2 | agent custom-linux-v1.3.0.1, custom-v1.3.0.2; hub custom.8 | Production (one Debian 13 node, one Windows node) |
| 11.1 | Agent edition tabs, install, switch and update lifecycle | agent custom-linux-v1.3.0.2, hub custom.9 | Production (acceptance led to 11.1.1) |
| 11.1.1 | One-command Linux enhanced install | hub custom.10 | Production attempt failed on Ubuntu 20.04 (OpenSSL 1.1), fixed by 11.1.2 |
| 11.1.2 | One-command install without OpenSSL | hub custom.11 | Production (owner-confirmed one-command install); CI 9-platform matrix |
| 12 | External access: REST, OpenAPI, MCP, credentials, scopes, access log | hub custom.12 | CI, plus Claude Code and the MCP Python SDK in development; production acceptance not recorded |
| 12 (decoupling) | Network-neutral listener, static-token MCP, public-exposure review (gate G-P) | hub custom.13 | CI; Grok Bot verified in production with real traffic (owner-confirmed); the full Stage A/B checklists are not recorded; the xAI API is not tested |
| Maintenance 1 | Upstream hub v1.6.1 and agent v1.3.1 (serde_json advisories fixed, rusqlite 0.44, Rust 1.100.1); installer status and sandbox rule; one-command docs | hub v1.6.1-custom.1, agents 1.3.1.1 | CI; see the release notes |
| Exposure UX v2 | Action-first exposure overview, node tabs, IPv4/IPv6 grouping, port-based service suggestions, guarded batch baseline edits, folded history, phone layout; additional and cross-network bindings notified (`custom/EXPOSURE.md`). Hub only | hub v1.6.1-custom.2 | Production (owner-accepted 2026-12-22: live MCP validation and desktop UI inspection, see below); not tested on a real phone |

Not repeated at closeout: benchmarks and security tests. Their results are in the release notes and
in `AI.md`, "公网暴露评审".

## 3. Open issues by priority

### Resolved in the first maintenance cycle (2026-12-13)

- **serde_json advisories** (RUSTSEC-2026-0649, -0650, -0659): upstream v1.6.1 and v1.3.1 ship
  `serde_json` 1.0.157, integrated instead of a fork-only patch. Fixed in the source of hub
  v1.6.1-custom.1 and agents 1.3.1.1; it reaches a node or a hub only when those are released and
  deployed. Earlier releases stay affected. From v1.6.1 upstream's `audit` warns, instead of failing,
  about an advisory that is fixed on the default branch but still in the latest release.
- **Upstream sync with workflow changes, a toolchain pin and the unused-dependency rule**: integrated by
  hand (`MAINTENANCE.md`, "First live integration").
- **Installer status block and the one-command documentation**: fixed in Linux enhanced 1.3.1.1.
- **The stale "Draft" line** on the `custom-linux-v1.3.0.2` release page: removed, assets untouched.
- **Production acceptance**: recorded as the owner confirmed it (above).
- **Exposure UX v2 production acceptance (2026-12-22, owner-reported).** The production hub was
  upgraded to custom-v1.6.1.2 by the operator. Live MCP validation and desktop UI inspection found:
  - all 19 nodes online; the 9 exposure-capable nodes collecting; the 10 unsupported nodes shown as
    unsupported;
  - 220 raw listener endpoints; the 3 existing unexpected endpoints unchanged, none added by the
    upgrade; no required endpoint missing;
  - baseline review states preserved (3 reviewed, 6 awaiting review);
  - the existing agents working unmodified; MCP address redaction intact;
  - the additive address-family and service-hint fields working on real nodes; 159 of 220 endpoints
    with a service suggestion, shown apart from observed process identity;
  - desktop: attention-first ordering, IPv4/IPv6 grouping, endpoint categories, folded loopback and
    link-local sections, display and notification preferences kept separate; the notification
    configuration as intended.

  **Not performed in that session** (none of these is recorded as passed):
  - independent inspection of the running container's digest and revision;
  - a real mobile device (only emulated 390 px screenshots in CI review);
  - batch baseline edits and history folding against production data;
  - actual notification delivery and the notification transition scenarios in production;
  - a new backup before the upgrade (skipped at the operator's discretion; rollback to
    custom-v1.6.1.1 is an in-place image change, but data written since cannot be restored from a
    pre-upgrade backup).

### P1: needs a decision soon

None open.

### P3: known limitations, act if they matter

1. Upstream's Linux commands leave the hub address unquoted. This is hardening, not exploitable from
   outside; best reported upstream. See `MAINTENANCE.md`.
2. Windows agent not verified on:
   - Windows Server 2016/2019, client Windows and physical machines;
   - hypervisors other than Hyper-V (CI) and VMware (production).

   Also not verified: persistence across a reboot on a real VPS, and the hub's booked traffic total.
3. External access:
   - distributed slow clients can deny the AI listener (never monitoring);
   - it shares the hub process;
   - the xAI API and the Grok app are untested (Grok Bot is verified);
   - snapshot rollbacks revive old credentials until 全部作废.
4. Cross-repository tests (an agent candidate against the hub) are dispatched by hand.
5. GitHub can silently switch off a fork's workflows. Only the run history shows it.

6. `chrono` 0.4.46 (an upstream dependency) is flagged unmaintained (RUSTSEC-2026-0543). It is
   informational, not a vulnerability; the audit lists it as an allowed warning. Left unchanged, as
   upstream ships it; watch for an upstream replacement.

### Optional future features (not planned)

- OAuth for ChatGPT-style connectors. Deferred until there is an actual requirement.
- The service inventory and security-update assistant (`INVENTORY.md`, design only).
- External reachability checks from selected probe nodes.
- Exposure process identification, Linux and Windows (Linux needs privileges the owner ruled out;
  Windows needs an agent release; `EXPOSURE.md`).
- Exposure association with the service inventory.
- Per-node exposure display preference overrides.
- A Telegram or webhook notice from the sync's report job.
- The reduced CI triggers proposed earlier (on hold).

## 4. Maintenance schedule

| When | Task | How |
|---|---|---|
| Automatic, daily | Upstream sync detection; dependency audit | `custom-upstream-sync`, `audit` (both forks; schedules run 11–14 h late) |
| Weekly | Confirm both forks still run their schedules | The `gh run list` loop in `MAINTENANCE.md`, "GitHub Actions" |
| Weekly | Read failed-run emails; check the latest `audit` result in both forks | Actions → audit |
| Per upstream release | Review the sync result, integrate, test, approve the release | §5 |
| Monthly | Check that a recent backup exists off the server, and restore one into a scratch container | `DEPLOYMENT.md` §1 and §4 |
| Before every release | Actions health check; notes written; all four hub workflows green on the exact commit | `RELEASE.md` |
| Every few months | Read upstream's issues and releases for agent or protocol changes | upstream repositories |
| As needed | Key rotation or revocation for the Linux enhanced edition | agent `custom/KEY-CEREMONY.md` |

## 5. Ongoing workflow

**Upstream releases and sync results.**
1. A failed `custom-upstream-sync` run emails you. The commit status `upstream-sync/<tag>` on `custom`
   says ready or needs-you.
2. Ready: review `compare/custom...sync/<tag>-<sha>`, then fast-forward `custom`.
3. Fast-forward `main` to the new tag (`MAINTENANCE.md`, "Updating `main`").
4. Agent first if both changed, then the hub with the new pins (`MAINTENANCE.md`, "Hub and agent
   together").

**Sync conflicts and workflow changes.**
- Integrate by hand on `sync/<tag>-manual` with your own credentials.
- Fork code lives in new files, and upstream files carry small hunks marked "Enhanced fork".
- `README.md` and `README.en.md` are fork-owned: on a conflict keep the fork's text, and update the
  upstream comparison if upstream added features.
- Afterwards, confirm that upstream's `release.yml` is still disabled.

**Testing and approving releases.**
1. Write the notes.
2. Dispatch `custom-release`, which reruns every test.
3. Approve at the protected `release` environment.
4. Verify the published assets and the anonymous image pull.

Never reuse or rewrite a tag; publish the next N instead.

**Agent releases.**
- Windows: `custom-release` in the agent repository, then pin the result in `windows-agent.pin`.
- Linux enhanced:
  1. Run `custom-linux-build`.
  2. Sign the two manifests offline.
  3. Run `custom-linux-publish` and approve.
  4. Optionally pin the release in `custom-linux-agent.pin`.

  Never rebuild or re-sign under a published version.

**Backups and rollback.**
- Back up before every upgrade: the panel's 数据 → 备份, plus the volume.
- Roll back in place to the previous image (`DEPLOYMENT.md` §4).
- Restoring any backup voids external-access credentials, so reissue them afterwards.
- Returning to an official image brings back automatic expiry extension.

**Bugs and compatibility issues found in use.**
1. Reproduce the problem and record it here or in an issue.
2. Branch `fix/<name>` from `custom`, with the smallest change and a test.
3. Push; custom-ci runs. Dispatch `custom-build`, and also `custom-windows-e2e` or
   `custom-ai-isolation` where the change affects them.
4. Fast-forward into `custom`, then release with the next N after approval.

If upstream is affected too, report it upstream. Prefer an upstream fix to a fork patch to an upstream
file.
