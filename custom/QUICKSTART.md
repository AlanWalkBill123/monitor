# Maintenance quick start (read this first, months later)

Project status, open issues and the maintenance schedule: `custom/HANDOVER.md`.

**What runs by itself:** every day, `custom-upstream-sync` in both forks checks
for a new official release. It integrates the release on a `sync/…` branch and
tests it. It never releases or deploys. Its outcome shows up in three places:
- the run summary
- a commit status `upstream-sync/<tag>` on the latest `custom` commit
- a GitHub email whenever the run fails because it needs you

**When a sync run reports something:**

| The run / status says | Do this |
|---|---|
| ready | Look at the compare link, merge the branch into `custom`, then release (below). |
| tests failed | Open the linked failed run. Fix on a `fix/` branch from the sync branch, then merge. |
| merge conflict / workflow change | Follow `custom/MAINTENANCE.md` → "Resolving a synchronization conflict". |
| custom moved | Nothing; tomorrow's run retries. Or run the workflow now. |

**If the agent changed:**
1. Release the agent.
2. Put its version, tag and SHA-256 into the hub's `windows-agent.pin` on a branch.
3. Run `custom-build` and `custom-windows-e2e` on that branch.
4. Merge, then release the hub.

**To release** (either repo):
1. Commit `custom/notes/custom-vX.Y.Z.N.md`.
2. Actions → `custom-release` → Run on `custom` (N, and type the tag).
3. Approve at the gate after reviewing the run.

**To add a feature:**
1. Start a Claude Code session in the repo and ask for it; it reads
   `AGENTS.md`.
2. Work happens on `feat/…`, and CI runs on push.
3. Merge into `custom`, then release.

**To upgrade production:**
1. Back up.
2. Set `image: ghcr.io/alanwalkbill123/monitor:vX.Y.Z-custom.N`.
3. Run `docker compose pull && docker compose up -d`.

**If nothing has happened for two months:** GitHub may have paused the daily
check. Actions → custom-upstream-sync → "Enable workflow".

**If a fork's Actions page shows no new runs at all**, even for a few days, GitHub
may have switched that fork's workflows off. It does this to forks with no
warning, and the API keeps reporting "enabled". Open the fork's Actions page
and enable workflows. See MAINTENANCE.md → "GitHub Actions: what to know".
Check both forks before every release.

**Never:**
- force-push
- push `v*` tags
- enable the upstream `release.yml`
- edit `main`, except to fast-forward it to an upstream tag

Everything else is in `custom/MAINTENANCE.md`.
