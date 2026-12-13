# Enhanced Monitor: maintenance guide

This covers both forks. The agent fork's `custom/MAINTENANCE.md` holds its
own specifics. Project status, open issues and the maintenance schedule:
`custom/HANDOVER.md`.

| | Hub | Agent |
|---|---|---|
| Fork | AlanWalkBill123/monitor | AlanWalkBill123/agent |
| Upstream | monitor-probe/monitor | monitor-probe/agent |
| Integrated upstream baseline | `custom/UPSTREAM` (v1.6.1) | `custom/UPSTREAM` (v1.3.1) |
| What the fork adds | dashboard and renewals, Windows install, asset management and cost recovery, resource and network analysis, inspections, exposure monitoring, agent editions, 外部接入 (`AGENTS.md`, "Scope of the fork") | the native Windows agent (`src/windows/`), exposure collection, the custom Linux edition |
| What it releases | `custom-vX.Y.Z.N` + `ghcr.io/alanwalkbill123/monitor:vX.Y.Z-custom.N` | `custom-vX.Y.Z.N` (Windows exe) and `custom-linux-vX.Y.Z.N` (custom Linux edition, signed offline); the official Linux agent is never republished |

## Branches

| Branch | Purpose |
|---|---|
| `main` | Clean upstream mirror. Never commit to it. |
| `custom` | The default branch: development and releases. |
| `feat/*`, `fix/*` | Your changes, merged into `custom` after CI. |
| `sync/<tag>-<custom sha>` | Upstream integration candidates, created by the sync workflow. |
| `sync-sim/*`, `test/*` | Simulations and tests only; delete them afterwards. |

There is no force-pushing anywhere. Upstream history is merged (`--no-ff`),
never rebased or squashed.

## Versions

| Thing | Rule | Example |
|---|---|---|
| Upstream baseline | `custom/UPSTREAM`: tag and commit, changed only by merging a sync branch | `v1.6.0` / `c08d61f…` |
| Cargo version | Upstream's, never edited by the fork | `1.6.0` |
| Hub release tag / image | `custom-vX.Y.Z.N` / `vX.Y.Z-custom.N`; N starts at 1 for each new upstream baseline | `custom-v1.6.0.3`, `custom-v1.7.0.1` |
| Windows agent reported version | `X.Y.Z.N`: digits only, so the hub's numeric comparison orders it | `1.3.0.1` |
| Windows agent release tag | `custom-vX.Y.Z.N`, where N = `WINDOWS_REVISION` in `src/windows/mod.rs` (the sync resets it to 1 on a new upstream version) | `custom-v1.3.0.1` |

`custom-release` refuses any number that isn't the next in its baseline's
sequence, an existing tag, an image that already exists, and a baseline older
than one already released. No `latest` tag is ever published.

## Automated upstream synchronization

`.github/workflows/custom-upstream-sync.yml` runs daily at 04:23 UTC on
`custom`, and on demand (Actions → custom-upstream-sync → Run workflow):

```
detect (read) ── nothing newer ─────────────────────────► summary "up to date", done
   │ newer stable release (numeric compare; drafts and prereleases skipped)
   │ (a moved upstream tag, or an API error, fails the run instead)
   ▼
integrate (contents: write; git only, no upstream code runs)
   │ fetch the release's exact commit (no upstream tags)
   │ sync/<tag>-<custom sha> from custom; merge --no-ff; record custom/UPSTREAM;
   │ agent: WINDOWS_REVISION back to 1 on a new upstream version
   ├─ conflict ────────────► report: conflicting files; nothing pushed
   ├─ upstream workflow change ─► report: needs you; nothing pushed
   ├─ custom moved meanwhile ───► nothing pushed; the next run retries
   ▼ push the sync branch
test (actions: write) ── dispatches existing CI on the branch, waits for runs of exactly that commit
   │ hub: custom-ci, custom-build (amd64+arm64 containers), custom-windows-e2e (pinned agent)
   │ agent: custom-ci (Linux + official hub e2e; Windows tests, service, traffic, virt)
   ▼
report (statuses, issues, PRs) ── summary; commit status upstream-sync/<tag> on the custom head
                                   (green = ready, red = needs you); the run fails when it needs you
                                   (GitHub emails failed runs); an issue and a PR only where the
                                   repository allows them
```

It never merges into `custom`, tags, releases, publishes or deploys.
Releasing stays with `custom-release` and your approval.

Repeats are suppressed:
- Runs are serialised by a concurrency group. A newer queued request replaces
  an older queued one.
- A sync branch for the same release and custom head means "in progress".
- Any attempt leaves the commit status `upstream-sync/<tag>` on the custom
  head it started from, and is not repeated until `custom` changes.

## Handling an upstream release

1. **Find out what happened.** You'll get a GitHub email for a failed
   `custom-upstream-sync` run. Read the run summary, or the commit status
   `upstream-sync/<tag>` on the latest `custom` commit. If Issues are
   enabled, there's also an issue labelled `upstream-sync`.
2. **Ready (all tests passed):** review the diff (`compare/custom...sync/<tag>-<sha>`), then merge:
   ```sh
   git fetch origin && git switch custom && git pull --ff-only
   git merge --ff-only origin/sync/v1.7.0-abc1234   # or merge the pull request
   git push origin custom
   ```
   If `custom` moved since the branch was made, a fast-forward is impossible.
   Run the sync workflow again: it builds a fresh branch from the new head and
   retests it.
3. **Release:** follow "Releases" below. For the hub, decide first whether it
   needs a new Windows agent (see "Hub and agent together").
4. **Tests failed:** the issue links the failed runs. Fix on the sync branch,
   never by editing upstream code silently:
   ```sh
   git switch -c fix/sync-v1.7.0 origin/sync/v1.7.0-abc1234
   # fix, commit, push, open a PR into custom; CI runs on push
   ```
5. **Close the issue** once merged, if there is one.

### Resolving a synchronization conflict

```sh
git fetch origin && git switch custom && git pull --ff-only
git fetch --no-tags https://github.com/monitor-probe/monitor <upstream commit from the issue>
git switch -c sync/v1.7.0-manual
git merge --no-ff FETCH_HEAD -m "sync: merge upstream v1.7.0 (<commit>)"
# resolve the listed files, keeping both upstream's change and ours:
#   fork-only code lives in new files; in upstream files, re-apply our small
#   hunks ("Enhanced fork" comments mark them)
#   README.md and README.en.md are the fork's own: keep ours, and update
#   their upstream comparison if upstream added features
git add -A && git commit
# record the baseline (and, in the agent, set WINDOWS_REVISION and the
# AGENT_VERSION concat back to "1" if Cargo's version changed):
sed -i 's/^tag=.*/tag=v1.7.0/; s/^commit=.*/commit=<commit>/' custom/UPSTREAM
git commit -am "sync: record upstream baseline v1.7.0"
git push -u origin sync/v1.7.0-manual        # custom-ci runs on push (sync/**)
```
Then dispatch `custom-build` and `custom-windows-e2e` on that branch, and merge
into `custom` when everything is green.

### Upstream workflow changes

The sync stops whenever upstream changes `.github/workflows/`, for two reasons:
GITHUB_TOKEN cannot push workflow files, and those files can publish. Integrate
as for a conflict, with your own credentials. Then check:
- `gh workflow list --all`: upstream `release.yml` must stay `disabled_manually`
  (hub), or stay unregistered and blocked by the `v*` tag ruleset (agent).
- Never enable an upstream publishing workflow.

### Updating `main` (upstream mirror)

It's independent of `custom`, and optional:
```sh
git fetch upstream --tags
git switch main && git merge --ff-only v1.7.0 && git push origin main
```
Only ever fast-forward. If `--ff-only` refuses, `main` was changed by mistake:
stop and ask. Pushing upstream workflow files needs your own credentials, not
the workflow's.

## Hub and agent together

- **Only the hub changes:** the hub sync tests against the pinned Windows agent
  (`windows-agent.pin`). Release a hub on its own; no agent release is needed.
- **Only the agent changes:**
  1. The agent sync tests Linux and Windows in the agent repo.
  2. Test it against a real hub: in the hub repo, Actions → custom-windows-e2e →
     Run, with `agent_branch` set to the agent's sync branch. The candidate's
     own CI build is embedded as a test build. GITHUB_TOKEN cannot dispatch
     across repositories, so this step is yours.
  3. Merge the sync branch, then release the agent (approval).
  4. Pin the new agent in the hub: edit `windows-agent.pin`
     (`<version> <tag> <sha256 from sha256sums.txt>`) on a branch, push, and
     dispatch `custom-build` and `custom-windows-e2e` on it. `custom-build`
     checks the hash and the build-provenance attestation, and that a tampered
     copy is refused.
  5. Merge, then release the hub (approval).
- **Both change:**
  1. Integrate and release the agent first.
  2. Then integrate the hub with the new pin, so the hub is tested against the
     agent that will actually ship with it.
- **An urgent hub security fix:** branch `fix/*` from `custom`, keep the
  current pin, run the three hub workflows, merge, and release the hub with the
  next number. No agent release is involved.

- **The custom Linux edition (Phase 11)** is released from the agent
  repository in two stages with the owner's offline signature
  (`custom-linux-build`, then `custom-linux-publish`; agent `custom/LINUX.md`).
  The hub does not bundle it. To relay it at `/agent/custom/<file>`, write
  `custom-linux-agent.pin` (`<version> custom-linux-v<version> <x86_64
  manifest sha256> <aarch64 manifest sha256>`, the hashes of the published
  `.manifest` files) on a branch, run custom-ci, merge, release the hub.
  Without a pin the route answers 404; nodes can always fetch from GitHub.
  `custom-build` checks the pinned release: both manifests' hashes, every
  file, each signature with the key at the build commit, and provenance.
  A signed release may be published again only as the identical files and
  signatures; never rebuild or re-sign under the same version (agent
  `custom/KEY-CEREMONY.md` §6.4).
- **Windows agent 1.3.0.2** (exposure collection) is released with the
  agent's `custom-release` as before, then pinned in `windows-agent.pin`.

### Agent editions in the panel (Phase 11.1)

- **Three tabs** in the install dialog and on the update page: Linux
  (official), Linux 增强版, Windows. A node's edition comes from its agent's
  hello (`/api/exposure` → `edition`), never from its version number:
  Windows and Linux 增强版 can report the same four-part version. Logic and
  commands: `web-admin/src/lib/editions.ts` (tests: `editions.test.ts`).
- **Versions** (`/api/version` → `fork_agents`): the newest stable
  `custom-linux-v*` and `custom-v*` releases of the agent repository (drafts,
  pre-releases and other tags left out), cached like the upstream lookup; and
  the relayed pin. Each edition's nodes are compared only with their own
  edition, and an unknown version is never shown as up to date.
- **Agent-only releases need no hub release.** Nodes that reach GitHub update
  from it as soon as a custom Linux release is published (update page,
  source GitHub). The relay (`/agent/custom/<file>`) serves only
  `custom-linux-agent.pin`, compiled in: GitHub-less and IPv6-only nodes that
  use it get a new version with the next hub release that pins it. The
  Windows agent is bundled, so a new Windows agent always needs a hub
  release; the update page says when GitHub has a newer one than the hub
  bundles.
- **The official `install.sh` is embedded in the signed custom installer**
  (agent `scripts/custom-linux/install-custom.sh`, for fresh installs). When
  an upstream sync changes `install.sh`, the agent's custom-ci warns; the
  next custom Linux release re-embeds it (`embed-official.sh`). Until then
  the embedded copy keeps working: both are complete official installers.
- **Compatibility tests:** `scripts/custom-lifecycle-e2e.sh` (custom-ci job
  `lifecycle`) runs, against this branch's hub and `install.sh`, with the
  agent branch of the same name (else `custom`) and throwaway keys: fresh
  增强版 install, the official update command refused on it, back to official
  with the 「Linux」 command, the 增强版 update command refused there, official
  → 增强版, update, up-to-date update, collection off kept. Run it on every
  upstream sync branch: it is the contract between upstream's `install.sh`
  and the custom flow.
- **One command (Phase 11.1.1, 11.1.2).** The 增强版 tab shows one
  installation command, like the official tab. Since custom.11 it runs the
  hub's own script, `custom-linux-oneclick.sh`, which the hub renders with
  the pinned release (version and both manifest hashes from
  `custom-linux-agent.pin`) and serves at `/agent/custom/oneclick.sh`; its
  SHA-256 is in `/api/version` (`fork_agents.linux_oneclick`) and in the
  command. The command downloads it, checks that SHA-256 and runs it as
  `sh -c` text with the data line as its argument (the download address and
  the line are single-quoted words, so nothing in a `--site` host or a token
  is shell syntax). The script needs curl and standard tools, **no
  OpenSSL**, and runs, in this order, each step only after the last passed:
  1. the line's words; only the pinned version; an installed 增强版 newer
     than the pin is refused (no downgrade) and pointed to the update command;
  2. a root-only staging directory, `/opt/monitor/.custom-oneclick-*`
     (0700), after checking that `/`, `/opt` (or its target) and
     `/opt/monitor` are real directories, root-owned and writable by root
     alone;
  3. the download (Hub 中转 or GitHub; curl's own TLS verification);
  4. the manifest's SHA-256 against the **pinned** value (never one from the
     download source), its layout, name, edition, architecture, version,
     both files by size and hash, a 64-byte signature;
  5. an installed 增强版 agent's `verify-release` (its own keys, revocation,
     downgrade rule) -- before any downloaded program runs;
  6. the downloaded agent's `verify-release`: the Ed25519 signature with the
     release's production keys (the binary is authenticated by step 4);
  7. the downloaded installer with `--first-install --manifest-sha256 <pin>`,
     which checks it all again and installs, switches or does nothing.

  **Trust.** It trusts the hub, as `install.sh` does. For a fresh install
  or a switch from the official agent, the pinned manifest hash is the
  anchor; custom-build verifies each pinned hash against the owner's
  signature and build provenance before a hub is released, but a hub that is
  compromised at run time could serve another script and hash, and then the
  release's verifier (authenticated only by that hash) protects nothing
  either. On a 增强版 machine, the installed agent's verdict comes first and
  cannot be overruled by the hub. The independent method -- the owner's own
  saved bootstrap with the data line alone -- stays in the dialog, collapsed,
  under 独立可信安装; it still needs OpenSSL 3 (on older systems: verify the
  manifest elsewhere and run the installer with `--manifest-sha256`).
  - **Versions.** The command installs only the pinned version, from either
    source. A newer GitHub release is reached with the update page's
    增强版 command (verified by the installed agent); the dialog says so.
  - **A new pin** needs nothing here: the script is rendered from the pin.
    Changing the script is a reviewed hub change; its Rust test checks the
    order above and the absence of OpenSSL.
  - The owner's bootstrap (`custom-linux-bootstrap.sh`, custom.10) is still
    served unchanged at `/agent/custom/bootstrap.sh` for commands copied
    from custom.10; custom-build still compares it with the agent's file at
    the pinned commit.
  - `scripts/custom-oneclick-e2e.sh HUB TARGET` (custom-ci job `oneclick`,
    a matrix) runs the command with the owner-signed releases on the runner
    VMs (x86_64, aarch64) and, as compatibility tests, in privileged
    containers on the runner's kernel: Ubuntu 20.04 and Debian 11 (OpenSSL
    1.1.1), Ubuntu 24.04, Debian 12 without `openssl`, Alpine with OpenRC
    (x86_64; Ubuntu 20.04 and Alpine also aarch64). The node side is
    `scripts/custom-oneclick-node.sh`: custom.10's command refused on OpenSSL
    1.1; fresh install and repeat without GitHub; collection off kept;
    tampered script, manifest, signature, binary and installer and missing
    files refused; on the official agent a bad signature refused by the
    release's verifier; 增强版 → official → (failed start rolled back) →
    增强版; the GitHub source; 1.3.0.1 → pin with the order of checks traced
    (strace); an installed agent's refusal stopping every downloaded program
    (strace); a newer installed agent not downgraded; the text the real
    dialog copies, run verbatim. The node's connection is confirmed in the
    hub except for the verbatim command, whose test certificate the agent's
    compiled-in roots do not trust (exit 3).

The hub never bundles an unreleased or unverified agent. Release builds only
take `windows-agent.pin`. Test builds (`--artifact`, `WINDOWS_AGENT_TEST_BUILD`)
are labelled 测试构建 and exist only in the e2e workflow.

## Adding your own features (also for future Claude Code sessions)

1. Read `AGENTS.md` and this file.
2. Get up to date, and confirm the baseline:
   ```sh
   git fetch origin && git switch custom && git pull --ff-only
   cat custom/UPSTREAM
   ```
3. Create a branch: `git switch -c feat/<name>` (or `fix/<name>`).
4. Read the upstream code you are touching. Make the smallest change:
   - fork-only code in new files (`custom/`, `*/Dashboard.tsx`-style)
   - small, commented ("Enhanced fork") hunks in upstream files
   - no refactoring of upstream code
5. Add tests next to the existing ones: `web-admin/src/lib/*.test.ts` and
   Rust `#[test]`.
6. Run the local checks (AGENTS.md), then commit in logical pieces.
7. `git push -u origin feat/<name>`. custom-ci runs on push. Dispatch
   custom-build (containers) and, for anything Windows-related,
   custom-windows-e2e on the branch.
8. Merge into `custom` with `--ff-only` once green. If a sync branch is open at
   the same time, merge one, rebuild or retest the other on top, then merge it.
9. Release when ready (below).

## Releases

Both repositories:
1. Write `custom/notes/custom-vX.Y.Z.N.md`, then commit and push it to `custom`.
2. Run Actions → custom-release on `custom`, with release `N` and confirm
   `custom-vX.Y.Z.N`.
3. The workflow reruns all tests and stops at the protected `release`
   environment. Review the run, then approve.
4. Hub: check the release, the image digest and anonymous pulls
   (`docker pull ghcr.io/alanwalkbill123/monitor:vX.Y.Z-custom.N`).
5. Hub: on a branch, set `PREVIOUS` in `.github/workflows/custom-build.yml`
   to the new release's image index digest, so the next candidate is tested
   as an upgrade from it.

Agent first, if both are being released; see above.

### Recovering from a partly failed release

| Failed at | State | What to do |
|---|---|---|
| guard / tests | nothing published | Fix, then rerun with the same N |
| hub publish: image pushed, release not created | image exists, no tag | Do not rerun (the guard refuses the existing image). Create the release by hand at the tested commit: `gh release create custom-vX.Y.Z.N bin/* --target <sha>` using the run's artifacts, with notes including the image digest. Or ask Claude Code to do it from the run. |
| hub publish: release created | complete | Nothing |
| agent publish: attestation done, release failed | no tag | Rerun the failed job (the guard allows it: no tag yet) |

Never delete or overwrite a published tag or image. Publish the next N instead.

### Binary sizes recorded (correction, Phase 11)

The custom.7 release notes state the hub binary grew by +299 kB (+3.36%)
amd64 and +217 kB (+2.76%) arm64. Measured on the published release assets
against custom.6, it grew by **+401,792 bytes (+4.51%) amd64** and
**+291,072 bytes (+3.69%) arm64**. Per the owner's decision the published
notes stay as they are; these are the figures of record.

## Production

Production upgrade and rollback are in `custom/DEPLOYMENT.md`. In short:
- Change the `image:` tag to the next `vX.Y.Z-custom.N` and run `docker compose up -d`.
- Back up first (panel 数据 → 备份, plus the volume).
- Roll back to an official image only knowing that the enhanced features go and
  automatic expiry extension comes back.

## GitHub Actions: what to know

- **Scheduled workflows** run only from the default branch (`custom`).
  - GitHub **disables them after 60 days without repository activity** in a
    public repo and emails the owner.
  - Re-enable in Actions → custom-upstream-sync → Enable workflow, or with
    `gh workflow enable custom-upstream-sync.yml -R AlanWalkBill123/<repo>`.
  - Any push to the repository counts as activity.
- **GitHub can also switch off a fork's workflows by itself, without the
  60-day rule.** It does this to save compute on forks. It happened to the hub
  fork between 2026-12-02 and 2026-12-07, and the owner re-enabled the
  workflows on the Actions page. What it looked like:
  - Nothing ran: no pushes, no schedules, no dispatches. The hub fork had no
    run after 2026-12-02. Its daily `custom-upstream-sync` and `audit` had
    never run on their schedule; every sync run until then was a manual
    dispatch.
  - The settings still said all was well. `gh api repos/<fork>/actions/permissions`
    reported `"enabled": true`, and `gh workflow list` showed every workflow
    `active`.
  - Only a dispatch revealed it: `gh workflow run …` failed with
    `HTTP 422: Actions has been disabled for this repository`.
  - The agent fork was not affected. Each fork is switched off on its own.

  **Silence is the only symptom.** A switched-off fork sends no failure email,
  because nothing runs to fail. Check now and then, and before every release,
  that both forks still run (or use the QUICKSTART line):
  ```sh
  for r in monitor agent; do
    gh run list -R AlanWalkBill123/$r -w custom-upstream-sync -L 1 \
      --json event,createdAt --jq ".[] | \"$r \(.event) \(.createdAt)\""
  done
  ```
  Each fork should show a `schedule` run from the last day or two. If one
  doesn't, open its Actions page and enable workflows there. GitHub shows the
  banner and the button only on that page. Then dispatch `custom-upstream-sync`
  once and confirm it starts. Re-enabling keeps each workflow's own state, so
  check that the upstream `release.yml` (and `custom-wsl1-poc`) still read
  `disabled_manually` in `gh workflow list --all`.
- **GITHUB_TOKEN limits:**
  - Its pushes trigger no workflows (hence the explicit dispatch).
  - It cannot push `.github/workflows` changes.
  - It cannot act on the other repository.
  - It can open pull requests only if the repository allows it (below).
- **Issues** are off in both forks: GitHub disables them for forks. The sync
  works without them, using the commit status, the run summary and
  failed-run emails. Turning them on (Settings → General → Features →
  Issues) adds one tracking issue per upstream release, but also opens a
  public issue tracker for anyone on your forks.
- **Pull requests by Actions:** off in both repositories ("Allow GitHub Actions
  to create and approve pull requests"), so the sync reports through issues
  with a compare link. Turning it on lets the sync open the PR itself. It also
  lets any workflow approve PRs, which matters only if branch protection with
  required reviews is ever added.
- **Supply chain:**
  - Actions are pinned to commit SHAs (comment shows the version).
  - `cross` is pinned to 0.2.5.
  - Update a pin only to a verified commit (`gh api repos/<o>/<a>/commits/<tag>`),
    then rerun CI.
- **Notifications:** GitHub emails issue activity to you by default. A
  Telegram, webhook or similar notification would go in the report job with a
  repository secret. None is configured.

## Known limitations

- **One live upstream integration so far** (hub v1.6.1, agent v1.3.1, on
  2026-12-13; below). Both runs stopped for a person, as designed.
- **Cross-repository tests are manual.** An agent candidate's hub e2e must be
  dispatched by hand (one click).
- **Workflow and conflict cases are manual.** Upstream workflow changes and
  merge conflicts always need you.
- **Prereleases.** With "Also consider upstream prereleases", the run compares
  numerically, and a prerelease sorts before its release.
- **Release candidates.** The sync branch is the release candidate: its
  workflow runs hold the test artifacts. It does not build release artifacts;
  `custom-release` does that at release time.

## First live integration: hub v1.6.1, agent v1.3.1 (2026-12-13)

Both `custom-upstream-sync` runs (dispatched, before the daily schedule)
stopped and pushed nothing: the agent on a `Cargo.toml` conflict, both on
upstream workflow changes. Integrated by hand on `sync/v1.6.1-v1.3.1` in
both repositories. What to expect again:

- **One branch name in both repositories.** The hub's custom-ci builds the
  agent branch of the same name (else `custom`). Integrating both upstreams
  at once, push both candidates under one name, or the hub tests the old
  agent.
- **Agent `Cargo.toml`.** The fork's feature and Windows dependency block
  sits right after upstream's last dependency line: a bump of that line
  conflicts. Keep both.
- **Merged `Cargo.lock` (hub).** It may be left referring to versions
  upstream removed (rmcp's `rand`, `getrandom` here). Let cargo repair it
  (`cargo metadata` without `--locked`) and review that no new version enters.
- **`rust-toolchain.toml`** (from v1.6.1 / v1.3.1) pins Rust. The custom
  workflows install that toolchain (`rustup toolchain install`) and add
  targets to it, as upstream's do; never install `stable` beside it.
- **Unused dependencies are denied** (`[lints.cargo]`, upstream). Upstream
  dependencies that only Linux code uses are named in
  `src/windows/mod.rs` (`use … as _;`) rather than moved in `Cargo.toml`.
- **`install.sh` changes** reach the custom Linux edition only through a new
  signed release: re-embed (agent `embed-official.sh`) and check the
  installer's own assumptions about the official unit (`check_hardening`:
  v1.6.1 leaves out seccomp directives where systemd lacks CAP_SYS_ADMIN).
- **Tests that name releases.** `custom-docker-test.sh` follows upstream's
  latest official agent (what the hub relays); `custom-build` tests an
  upgrade from the previous custom release by digest (`PREVIOUS`, see
  "Releases").

## Resolved in agent 1.3.1.1

Recorded at custom-v1.6.0.10 (2026-12-10), fixed on the v1.3.1 sync branch:
item 1 in `install-custom.sh` (status read after the change), item 2 in the
agent's `custom/LINUX.md` ("Two ways to install"). The bootstrap's header is
left as it is: it remains true for the bootstrap, and any change to the file
would change the SHA-256 owners have recorded.

1. **The installer's closing status block describes the machine as it was
   before the change.** The signed 1.3.0.2 `install-custom.sh` prints it from
   the state read at the start: a fresh install shows "agent: not installed /
   exposure: not collected by this edition", an upgrade from 1.3.0.1 shows
   1.3.0.1. What is installed is correct, as the line before it says. The one
   command makes this output visible to every installer, so re-read the state
   before printing it.
2. **Agent documentation predates the one command.** The bootstrap's header
   comment says never to take it from the hub, which remains true only for
   the independent method; the agent's `custom/LINUX.md` describes only the
   data-line flow. Describe both: the hub's one command (trusts the hub) and
   the independent bootstrap (does not).

## Pending: upstream's Linux commands leave the hub address unquoted

Recorded at custom-v1.6.0.10 (2026-12-11), for a later fix here or a
responsible report to upstream (monitor-probe/monitor). No release was made
for it.

- **Where:** upstream's `web-admin/src/lib/commands.ts`, `scriptCommand`.
  Every command it builds puts the hub address into the shell unquoted, twice:
  in the download address (`curl -fsSL ${site}/install.sh`) and as
  `--server ${site}`. That covers the 「Linux」 tab's install, register,
  uninstall and update commands, and the fork's `guardOfficial`, which wraps
  the update command.
- **Why it can matter:** the address is checked as an https domain entry
  (`provisioningSite` in the panel, `https_domain` in `src/api.rs`), but URL
  parsing allows `$`, `(`, `)`, `` ` ``, `;`, `&` and `'` in a host.
  `--site https://a$(uname).example.com` produces a command that runs `uname`
  when it is pasted on a node (shown for the 增强版 command before custom.10's
  fix).
- **Who can trigger it:** only the hub's own `--site` value, or the address the
  admin's browser is actually on. Both are under the hub administrator's
  control, and a real DNS name cannot contain these characters. So this is
  hardening, not an exploitable hole from outside. Upstream's `install.sh`
  itself is not affected.
- **Fork side, done:** the 「Linux 增强版」 command quotes its download address
  and its parameter line (custom-v1.6.0.10, `editions.ts`, tested with hostile
  hosts). Windows commands quote with `psQuote`.
- **Suggested fix**, preferably upstream so the fork carries no patch to an
  upstream file: either quote both uses of `site` in `scriptCommand` (and keep
  `--server` as one word), or accept only LDH host names (`[a-z0-9.-]`, after
  the URL's own punycode conversion) in `provisioningSite` and `https_domain`.
  The second also refuses such a `--site` at the hub. If fixed only here, keep
  the change small, cover it in `api.test.ts` and the lifecycle test's
  `OFFICIAL_INSTALL`, and record it among the conflict points for upstream
  syncs.

## Verification record (Phase 6, 2026-12-02)

**Live** means against the real upstream repositories. **Simulated** means a
temporary `test/upstream-sim-*` branch of the fork stood in for an upstream
release (no tags, nothing published); those branches have since been deleted.
**Fixture** means `scripts/custom-upstream-sync.test.sh`, local throwaway
repositories, also run in custom-ci.

| Scenario | How | Result |
|---|---|---|
| No update | live, both forks | "up to date" in about 15 s; nothing created |
| Duplicate simultaneous requests | live, both forks | serialised by the concurrency group; both "up to date" |
| Hub upstream change, clean, version 1.6.1 | simulated ([run](https://github.com/AlanWalkBill123/monitor/actions/runs/46933074610)) | integrated; custom-ci, custom-build (amd64 and arm64), custom-windows-e2e passed on the exact candidate; status "ready" |
| Agent upstream change, version 1.3.0 → 1.3.1 | simulated ([run](https://github.com/AlanWalkBill123/agent/actions/runs/46933076682)) | integrated; Windows revision reset (reports 1.3.1.1); Linux and Windows CI passed |
| Agent candidate against a real hub | simulated ([run](https://github.com/AlanWalkBill123/monitor/actions/runs/46933387023)) | the hub's Windows e2e with agent 1.3.1.1 from the sync branch passed |
| Merge conflict | simulated ([run](https://github.com/AlanWalkBill123/monitor/actions/runs/46933795734)) and fixture | `web-admin/src/pages/Nodes.tsx` listed; nothing pushed; status failure; run red |
| Upstream workflow change | simulated ([run](https://github.com/AlanWalkBill123/monitor/actions/runs/46933836848)) and fixture | stopped for review; nothing pushed |
| Failed compatibility test | simulated ([run](https://github.com/AlanWalkBill123/monitor/actions/runs/46933939629)) | custom-ci failed (only the injected test); reported with run links; status failure |
| Same attempt again (same custom head) | simulated | stopped in detect; no repeat |
| Same integrated release again | simulated | "in progress"; nothing created |
| custom moving mid-run | fixture | stale candidate not pushed; next run rebuilds and lists the superseded branch |
| Moved upstream tag, releases API failure | fixture | run fails; never reported as "no update" |
| Drafts, prereleases, numeric versions (1.10 > 1.9) | fixture | correct |
| Release version guard (next N, reuse, gaps, downgrade, new baseline) | local, bash | correct |
| Missing or invalid Windows agent provenance | live in every custom-build with a pin | a one-byte-altered copy fails `gh attestation verify` |
| Anything published | checked after all of the above | no tag, release or image added |

Problems found by these tests and fixed before completion:
- Issues are disabled on forks, so reporting moved to commit statuses.
- GitHub's filtered run listings lag behind, so runs are now matched from the
  unfiltered list.
- A single downloaded artifact is extracted flat.
