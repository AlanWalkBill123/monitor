# Enhanced Monitor: project closeout and maintenance handover

As of **2026-12-13** both forks are in **maintenance mode**:
- no feature development is planned;
- changes are upstream integrations, bug fixes and compatibility fixes.

This page is the entry point. The procedures themselves stay in:
- `MAINTENANCE.md` (branches, sync, conflicts, hub and agent together);
- `QUICKSTART.md` (one page);
- `RELEASE.md`;
- `DEPLOYMENT.md`;
- the agent repository's `custom/MAINTENANCE.md`, `custom/LINUX.md` and `custom/KEY-CEREMONY.md`.

## 1. Released versions

| Component | Current release | Base |
|---|---|---|
| Hub | [`custom-v1.6.0.13`](https://github.com/AlanWalkBill123/monitor/releases/tag/custom-v1.6.0.13) (commit `945d817`), image `ghcr.io/alanwalkbill123/monitor:v1.6.0-custom.13` | upstream hub v1.6.0 |
| Windows agent | [`custom-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-v1.3.0.2), bundled in hub custom.8–13 | upstream agent v1.3.0 |
| Linux enhanced agent | [`custom-linux-v1.3.0.2`](https://github.com/AlanWalkBill123/agent/releases/tag/custom-linux-v1.3.0.2) (commit `cf4653a`, key `c826f2eb00a37af9`), pinned in hub custom.9–13 | upstream agent v1.3.0 |
| Official Linux agent | upstream v1.3.0, unchanged, relayed by the hub | — |

`main` in both forks equals the upstream release tag it mirrors (v1.6.0 / v1.3.0). That is the latest
upstream release; upstream's later commits on its `main` are unreleased.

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
| 11.1.2 | One-command install without OpenSSL | hub custom.11 | CI (9-platform matrix); production acceptance not recorded |
| 12 | External access: REST, OpenAPI, MCP, credentials, scopes, access log | hub custom.12 | CI, plus Claude Code and the MCP Python SDK in development; production acceptance not recorded |
| 12 (decoupling) | Network-neutral listener, static-token MCP, public-exposure review (gate G-P) | hub custom.13 | CI; production acceptance not recorded; Grok and xAI not tested |

Not repeated at closeout: benchmarks and security tests. Their results are in the release notes and
in `AI.md`, "公网暴露评审".

## 3. Open issues by priority

### P1: needs a decision soon

1. **Dependency advisories in shipped releases.** The scheduled `audit` workflow has failed daily in
   both forks since 2026-12-07 (agent) and 2026-12-09 (hub). It reports `serde_json` 1.0.154,
   RUSTSEC-2026-0649, -0650 and -0659, one of them a stack overflow when parsing untrusted input. Every
   current hub and agent release ships 1.0.154, as do upstream v1.6.0 and v1.3.0. Upstream fixed it on
   its `main` (#227), which is not released yet. The options are:
   - wait for the upstream release and integrate it through the sync;
   - make a fork-only `Cargo.lock` update and release it (hub custom.14 and new agent builds, the Linux
     one signed offline).

   Either way, the hub process uses `panic = "abort"`.
2. **Production acceptance of hub custom.11–13 is not recorded.** Before declaring them production
   verified, complete the checklists in each release's production procedure (custom.13: Stage A, and
   Stage B if external access is used).
3. **The next upstream release will not integrate automatically.** Upstream's unreleased changes:
   - edit `.github/workflows/` (the sync stops for manual integration);
   - add `rust-toolchain.toml`, pinning Rust 1.100.1 (check the fork's MSVC, musl and `cross` builds
     with it);
   - deny unused dependencies in `Cargo.toml` (check the fork's feature- and target-specific
     dependencies);
   - change `install.sh` and `install-hub.sh`. The Linux enhanced installer embeds `install.sh`, so a
     new signed Linux enhanced release follows (re-embed, sign offline, publish).

   Follow `MAINTENANCE.md`, "Resolving a synchronization conflict" and "Upstream workflow changes".

### P2: fold into the next agent release

4. The signed 1.3.0.2 installer's closing status block shows the machine as it was before the change.
   This is cosmetic. See `MAINTENANCE.md`, "Pending for the next agent release".
5. Agent `custom/LINUX.md` and the bootstrap header still describe only the data-line flow, not the
   hub's one command.
6. The published `custom-linux-v1.3.0.2` release page still begins its notes with "Draft, not yet
   released". The repository copy is corrected. Editing the published release text needs the owner's
   approval.

### P3: known limitations, act if they matter

7. Upstream's Linux commands leave the hub address unquoted. This is hardening, not exploitable from
   outside; best reported upstream. See `MAINTENANCE.md`.
8. Windows agent not verified on:
   - Windows Server 2016/2019, client Windows and physical machines;
   - hypervisors other than Hyper-V (CI) and VMware (production).

   Also not verified: persistence across a reboot on a real VPS, and the hub's booked traffic total.
9. External access:
   - distributed slow clients can deny the AI listener (never monitoring);
   - it shares the hub process;
   - Grok and xAI are untested;
   - snapshot rollbacks revive old credentials until 全部作废.
10. Cross-repository tests (an agent candidate against the hub) are dispatched by hand.
11. GitHub can silently switch off a fork's workflows. Only the run history shows it.

### Optional future features (not planned)

- OAuth for ChatGPT-style connectors. Deferred until there is an actual requirement.
- The service inventory and security-update assistant (`INVENTORY.md`, design only).
- External reachability checks from selected probe nodes.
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
