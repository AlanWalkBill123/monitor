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
