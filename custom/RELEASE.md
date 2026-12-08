# Enhanced Monitor Hub: CI and release process

## Workflows

| File | Trigger | Permissions | Publishes |
|---|---|---|---|
| `ci.yml` (upstream) | push to `main`, PRs | read | nothing |
| `audit.yml` (upstream) | schedule, `Cargo.lock` changes | read | nothing |
| `release.yml` (upstream) | `v*` tags | **disabled in this fork** | (would publish) |
| `custom-ci.yml` | push to `custom`, `feat/**`, `fix/**`, `sync/**`; manual; called by release | read | nothing |
| `custom-build.yml` | push to `custom`; manual; called by release | read | nothing (builds binaries and both image platforms, runs `scripts/custom-docker-test.sh`) |
| `custom-release.yml` | **manual only** | read, plus write in the `publish` job | GitHub release + GHCR image |

Pushing commits to any branch can never publish: no workflow that publishes has
a push or tag trigger. The upstream `release.yml` stays disabled. Check it with
`gh workflow list --all`, and never re-enable it.

## Names

For `Cargo.toml` version `X.Y.Z`, which is always upstream's and never edited,
and fork release `N`:

| Artifact | Name |
|---|---|
| Git tag / GitHub release | `custom-vX.Y.Z.N` |
| Container image | `ghcr.io/alanwalkbill123/monitor:vX.Y.Z-custom.N` |
| Version the hub reports | `X.Y.Z` (upstream's, so the Update page compares against upstream) |

No `latest` image tag is published.

## Supply chain

- Every external action in the `custom-*` workflows is pinned to a full commit
  SHA. Each SHA was checked as a verified commit of the tagged release named in
  its comment.
- `cross` is installed with `--locked --version 0.2.5`, the version the builds
  were tested with.
- To update a pin, resolve the new tag to its SHA with
  `gh api repos/<owner>/<action>/commits/<tag>`, check
  `.commit.verification.verified`, and run custom-ci and custom-build again.
- Upstream's own workflows are left as upstream wrote them.

## Windows agent and the hub: release order

The hub bundles exactly one Windows agent, named by `windows-agent.pin`
(`<version> <agent release tag> <sha256>`). A hub release therefore follows
an agent release.

1. **Agent.** In AlanWalkBill123/agent, run custom-release
   (`custom-v1.3.0.N`). It reruns the agent's full CI, including the
   Windows service test, waits for approval, attests the executable's build
   provenance and publishes it.
2. **Pin.** On a branch of this repository, write the release into
   `windows-agent.pin`, for example:
   ```
   1.3.0.1 custom-v1.3.0.1 <sha256 from the agent release's sha256sums.txt>
   ```
   Then push. custom-build downloads the asset and refuses it unless its hash
   matches the pin and its provenance attestation names the agent's
   custom-release workflow. custom-windows-e2e can be dispatched against the
   result.
3. **Hub.** Merge into `custom`, then run this repository's custom-release.
   Its guard refuses to run without a pin, so a release never carries a CI
   test build. Those are labelled 测试构建 in the panel and come only from
   `scripts/windows-agent.sh --artifact`.

The hub never fetches the Windows agent at runtime. A new agent release
needs a pin bump and a hub release.

The custom Linux agent edition (Phase 11) is not bundled. `custom-linux-agent.pin`
names the one release `/agent/custom/<file>` may relay (fetched from GitHub,
checked against the pinned manifest hashes); it is empty until the owner has
published a signed release. See `custom/EXPOSURE.md` and the agent's
`custom/LINUX.md`.

## Publishing a release (owner)

1. `custom` is green in `custom-ci` and `custom-build`. The amd64 and arm64
   images each pass the container test on a runner of their own architecture.
   The release notes are committed as `custom/notes/<tag>.md`.
2. Actions → **custom-release** → Run workflow on branch `custom`:
   - `release`: `N`
   - `confirm`: the exact tag, for example `custom-v1.6.0.1`
3. The run first refuses if any of these is wrong: the branch, the release
   number, the confirmation, or an existing tag or image.
4. It then reruns the full CI and the image build and container test.
5. The `publish` job waits for approval in the `release` environment. Approve it
   only after checking the summary: commit, tag, image.
6. `publish` pushes the multi-platform image, then creates the GitHub release.
   The release carries the tested binaries, `sha256sums.txt`, the commit and the
   image digest. The tag is created at the tested commit.
7. First release only: make the GHCR package public (see `DEPLOYMENT.md`).

## Optional additional safeguard

A repository ruleset can block creating `v*` tags, so an upstream-style tag can
never be pushed to the fork by accident:

Settings → Rules → Rulesets → New tag ruleset → target `v*` → restrict creations.

This is not configured at present. The disabled `release.yml` and the
`custom-v*` namespace already prevent publishing.
