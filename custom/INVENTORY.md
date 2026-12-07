# Service inventory and security-update assistant: future phase, design only

Status: **design only. Nothing here is implemented.** It is a separate phase,
to be scheduled after Phases 8–10 and only with the owner's approval. Phase 7's
manual service list (资产 → 服务清单) stays as it is until then.

Legend: **[C]** confirmed in this repository, **[A]** assumption to verify,
**[R]** recommendation.

## 1. Goal

For each VPS, know what actually runs:
- operating system and kernel;
- containers, with the image digest really running;
- Compose projects;
- system services;
- application versions that can be identified reliably.

From that, history and checks follow:
- keep a history of changes;
- show when an upgrade really took effect;
- match the inventory against official advisories and established scanners.

Then expose it read-only, scoped, to the owner's AI assistant.

## 2. Boundaries: unchanged from the monitoring model [C]

The hub today receives metrics from agents over an authenticated WebSocket. It
sends them **nothing to execute**:
- no shell;
- no command channel;
- no file access;
- the Linux agent download is signature-checked.

This phase keeps all of that. Specifically, it will **never**:

- expose a Docker or Podman socket to the hub, the panel or an assistant;
- run remote commands, or let anyone configure a command, script or path to read;
- upgrade, restart or change anything on a node;
- collect credentials, environment variables, command lines with arguments,
  container labels holding secrets, mounted file contents, or anything under
  `/home`, `/root` or application data directories;
- give an assistant write access, or read access beyond the inventory.

## 3. Architecture [R]

```
VPS                                         Hub (admin only)
┌──────────────────────────────────────┐    ┌──────────────────────────────┐
│ monitor-agent (unchanged)            │──▶ │ metrics (unchanged)           │
│                                      │    │                              │
│ monitor-inventory (new, opt-in)      │──▶ │ POST /api/inventory/report    │
│  fixed collectors, read-only         │    │  node-token auth, size-capped │
│  runs from a timer, exits            │    │ inventory rows + history      │
└──────────────────────────────────────┘    │ advisory matching (hub side)  │
                                            │ GET /api/inventory/... admin  │
                                            │ scoped read token → export   │
                                            └──────────────────────────────┘
```

- **A separate binary**, `monitor-inventory`, not a feature of
  `monitor-agent`. The agent stays the upstream agent, keeps its upstream
  update path, and gains no new privileges. An operator who never installs the
  collector has exactly today's system.
- **Push, not pull.** The collector runs from a systemd timer or OpenRC cron,
  once a day plus on demand by the operator on the host. It sends one JSON
  report and exits. The hub never connects to the node and never triggers a
  collection.
- **Authentication:** the node's existing token, presented the way the agent
  presents it. A report for another node is refused. Reports are capped
  (proposed 256 KiB) and rate-limited (proposed 1 per 10 minutes).

## 4. What the collector reads: fixed logic only

| Item | Source | Privilege | Notes |
|---|---|---|---|
| OS, version | `/etc/os-release` | none | |
| Kernel | `uname -r` equivalent (syscall) | none | |
| Packages (optional) | dpkg status file, `/lib/apk/db/installed`, rpmdb read-only | none / read | names and versions only; needed for OS advisories |
| systemd services | D-Bus `ListUnits` (read-only), unit names, active state, `ExecStart` **binary path only** | none for listing | arguments never sent |
| OpenRC services | `rc-status --all` parse of `/run/openrc` state | none | |
| Containers | Docker Engine API `GET /containers/json`, `GET /images/{id}/json` through the socket, **read-only endpoints on an allow-list** | membership of `docker` group or a socket proxy limited to GET on those paths | see §5 |
| Compose projects | the `com.docker.compose.project` / `.service` labels of those containers | as above | other labels are dropped |
| App versions | only from reliable sources: image digest + the image's OCI `org.opencontainers.image.version` label; package manager versions; a binary's own `--version` is **not** run | — | heuristics such as banner scraping are out |

- **Allow-list, not deny-list:** the collector serializes only the fields named
  above. Environment, mounts, command arguments, labels other than the Compose
  pair and image version, network secrets and logs are never read into the
  report.
- **Docker access** gives root-equivalent power if the socket itself is
  exposed. Two options, both documented and neither the default:
  1. **[R] Socket proxy** (for example a tecnativa-style proxy) on the host,
     allowing only `GET /containers/json`, `GET /images/*/json` and
     `GET /version`. The collector talks only to the proxy.
  2. The collector runs as a dedicated user in the `docker` group, with the
     residual risk stated in the install guide.
  Containers are optional. A host without either option reports OS, packages
  and services only.

## 5. Image identity: digests, not tags

For each running container, the report carries:

- `image_id`: the local image ID (`sha256:…`, the config digest), which is
  what actually runs;
- `repo_digests`: the registry manifest digests the image was pulled as
  (`ghcr.io/x/y@sha256:…`), when Docker kept them;
- the tag the container was created from, kept only as a label: tags are
  mutable and never used for matching on their own;
- `created`, and the `org.opencontainers.image.version` and `.revision`
  labels when present.

Matching an advisory to an image needs the digest, because `nginx:1.27`
can name many digests. Where an image was built locally and has no registry
digest, the page says so, and matching falls back to the package list inside
the image (§8, scanner).

## 6. Hub storage [R]

This phase needs tables, unlike Phases 7 and 7.1, because history is
append-heavy. Before implementation, decide on one of:
- **(a)** a separate SQLite file next to `monitor.db` (`inventory.db`) owned
  by the fork, with its own `user_version`. Upstream's `SCHEMA_VERSION` stays
  untouched, so no counter collision. Its own backup entry is added to 数据.
- **(b)** wait for upstream to offer an extension-table mechanism.

**[R] (a).** It keeps the rule of no conflicting upstream migration numbers. A
rollback ignores the extra file.

| Table | Rows |
|---|---|
| `inv_snapshot(node, ts, hash)` | one per accepted report whose content changed |
| `inv_item(snapshot, kind, name, version, digest, extra)` | os / package / service / container / compose |
| `inv_change(node, ts, kind, name, from, to)` | derived diff, for history and "upgrade verified" |

Identical reports only refresh `last_seen`; the content hash avoids storing
duplicates.

## 7. History and upgrade verification

- **Changes:** each accepted report is compared with the previous snapshot, and
  rows are added for: added, removed, version changed, digest changed with the
  same tag (a re-pull), and service state changed.
- **Upgrade verification:** an advisory, or an upgrade note the administrator
  enters, names a minimum fixed version or digest. The node shows 「已验证」 only
  when a report after that time contains it. A tag change alone never counts.
  Not seeing a report for N days shows 「未知」, never 「已修复」.

## 8. Advisory matching [R]

Prefer established sources over home-grown parsing:

| Kind | Source | How |
|---|---|---|
| OS packages | Debian Security Tracker JSON, Ubuntu OVAL / USN, Alpine secdb, RHEL OVAL | hub downloads the public feed for the distributions actually reported, matches package + version with the distribution's version ordering |
| Container images | **OSV.dev** API (ecosystem + package + version), and/or a scanner such as **Trivy** or **Grype** run by the operator against a digest | hub-side OSV queries send only package names and versions, never node names; scanner results can be uploaded as SARIF/JSON by the collector if the operator runs the scanner locally |
| Applications | vendor advisories via OSV / GitHub Security Advisories where an ecosystem exists | only for versions from reliable sources (§4) |

- Outbound feeds are fetched by the hub, cached, and opt-in, like the
  exchange rates in Phase 7.1 (`finance.rs`). They use fixed HTTPS addresses
  and validated, size-bounded responses.
- A queried package name and version can still say what runs. The settings
  page states which feeds receive queries, and offline matching from
  downloaded feeds is preferred.
- Matches are **advisory**. Each finding links to the source and shows what
  data it was based on. Nothing is upgraded.

## 9. Read-only API for the owner's AI assistant [R]

- **Scoped token:** created in the panel and shown once. Its scopes are
  `inventory:read`, optionally `findings:read`, and optionally limited to a
  node group.
  - Stored hashed, like sessions. Revocable, and expires by default (proposed
    90 days).
  - It is **not** an admin session. It cannot read settings, tokens, assets,
    payments or notes.
- **Endpoints:**
  - `GET /api/inventory/export?format=json`: the current snapshot per node,
    restricted to its scope.
  - `GET /api/inventory/changes?since=`: the history.
  - `GET /api/inventory/findings`
- **Rate limits** apply per token. Every call is logged with the token's name,
  never its value.
- Node names can be replaced by aliases in the export when the owner prefers
  the assistant not to see them.

## 10. Resource budget on small VPS [A → measure]

Target for a 1 vCPU / 512 MB host:
- the collector runs for under 2 s and peaks under 30 MB RSS;
- it uses nothing at rest, because it exits;
- a report is under 50 kB (about 400 packages at ~100 bytes each), compressed
  in transit.

Measure on Debian 12, Alpine 3.20 and a host with 30 containers before
committing to these numbers.

On the hub, matching against downloaded feeds is the main cost. Debian's
tracker JSON is tens of MB. Proposed handling:
- fetch it at most daily;
- parse it streaming;
- keep only entries for packages some node reports;
- skip it entirely when no Debian node exists.

## 11. Rollout

1. Collector with OS, kernel and services only (no Docker), plus history.
2. Containers through the socket proxy, with digests.
3. Package lists and OS advisory matching.
4. OSV for container ecosystems, and scanner upload.
5. Scoped assistant token and export.

Each step needs its own review, and the collector's permission model needs
explicit owner approval before step 2.
