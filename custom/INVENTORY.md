# Service inventory and security-update assistant: future phase, design only

> **Direction for Phase 11, set by the owner on 2026-12-07.** Phase 11 is
> lightweight **network exposure and listening-port monitoring**, not a full
> software inventory. It covers listening endpoints and whether they are
> exposed to the public:
> - Only the existing agent's permissions and sandbox (§2–§4 below), with no
>   Docker group, no sudo rules, no privileged helper collectors and no remote
>   execution.
> - Optionally, external TCP reachability checks from probe nodes the
>   administrator selects explicitly and that are not on any allow-list.
> - The complete endpoint inventory is never sent automatically to a third
>   party.
>
> The full inventory and advisory matching described below are design context
> for the later Phase 12 (AI-assisted security update recommendations and
> upgrade verification). Neither agent is changed before then.

Status: **design only. Nothing here is implemented, and neither agent has been
changed.** It is a separate phase, scheduled only with the owner's approval and
not before Phases 8–10. Phase 7's manual service list (资产 → 服务清单) stays as
it is until then.

Revised 2026-12-07 to the owner's requirements:
- Discovery is built **into the existing Monitor Agent** and uses **only its
  current permissions**.
- It discovers what is visible from there, skips what is not, and is completed
  by hand.

Legend: **[C]** confirmed in this repository or the agent repository, **[A]**
assumption to verify on real hosts, **[R]** recommendation.

## 1. Goal

For each VPS, record what runs and at which version: the operating system,
packages, system services, containers where they can be seen, and
applications. Each version carries its source and how far it is verified.
The record keeps a history of changes, verifies upgrades, matches against
security advisories, and offers a scoped read-only export for the owner's AI
security assistant. Anything discovery cannot see, the administrator adds by
hand.

## 2. Hard limits

Discovery must never:

- **elevate privileges**:
  - no root;
  - no `sudo` rule;
  - no setuid helper;
  - no added Linux capability;
  - no change to `NoNewPrivileges=yes`;
  - no LocalSystem on Windows;
- **add the agent to the `docker` group**, or to any other group, or open a
  container runtime's socket or named pipe in any other way;
- **add a privileged auxiliary collector**: no second service, timer or helper
  running with more rights than the agent;
- **execute anything it is told to**: no remote execution, no command channel,
  no command, script, path or pattern configured from the hub. Discovery logic
  is fixed in the agent binary;
- **run other programs to probe them**: no `--version` invocations, no banner
  grabbing, no shelling out to `dpkg`, `systemctl` or `docker`. It reads
  files and calls read-only system APIs;
- **collect credentials or secrets**:
  - no environment variables;
  - no process command lines (they carry passwords and tokens);
  - no unit `Environment=` or `EnvironmentFile=`;
  - no container labels beyond those named below;
  - no file contents outside the fixed list in §4;
  - nothing under `/home`, `/root`, application data directories or the
    Windows user profiles.

What it cannot read, it **skips silently and reports as unavailable**, by
category, without trying another way. Unavailable is shown as 不可见 in the
panel, never as "none installed".

## 3. Where it runs: inside the existing agent [C]

| Platform | Account and sandbox today | Source |
|---|---|---|
| Linux (systemd) | `User=monitor-agent` (system user, no shell, no home), `NoNewPrivileges=yes`, `RestrictSUIDSGID=yes`, `ProtectSystem=strict` (file system read-only), `ProtectHome=yes`, `PrivateTmp=yes`, `PrivateDevices=yes`, `RestrictAddressFamilies=AF_INET AF_INET6 AF_NETLINK AF_UNIX`, `MemoryMax=64M` | hub `install.sh` |
| Linux (OpenRC) | `supervise-daemon` with `command_user="monitor-agent"`; no namespace sandbox | hub `install.sh` |
| Windows | service account `NT AUTHORITY\LocalService`, never LocalSystem; tested in `scripts/windows-service-test.ps1` | agent `AGENTS.md` |

Discovery adds code to the agent and **no permission, group, unit directive,
capability or account change**. The sandbox above stays as written. A
discovery step that needs something it forbids is simply not done.

### 3.1 Decision needed before implementation: the Linux agent [C]

Today the hub relays the **official, upstream-signed Linux agent**
(`AGENT_SIGNING_KEY`, `/agent/{arch}`). `AGENTS.md` forbids changing that
distribution or its signature check. Building discovery into the Linux agent
therefore needs one of:

1. **[R] Contribute discovery upstream** to `monitor-probe/agent`. The Linux
   agent stays official and signed; the fork hub receives the new report.
2. **Ship a fork-built Linux agent**, as is already done for Windows:
   - its own release, provenance attestation and pin;
   - a fork signing key;
   - the hub serving it beside, or instead of, the official one.

   This changes the Linux distribution path, so `AGENTS.md` and the owner must
   approve it explicitly.
3. **Windows first.** The Windows agent is already fork-built (`custom-v1.3.0.1`,
   pinned and attested), so discovery could start there without touching the
   Linux path.

Until this is decided, Linux discovery is not built.

### 3.2 Protocol [R]

- A new, optional report type on the agent's existing authenticated WebSocket:
  `inventory`. Its JSON is versioned (`"v": 1`) and capped at 256 KiB.
- The agent sends it:
  - at startup, after a delay;
  - then every 6 hours, and only when its content hash changed;
  - otherwise it sends just the hash.
- The hub never requests a collection, and sends nothing that changes what is
  collected. On/off is a fixed agent setting, the same one-line style as
  `--iface`, so a node opts in locally.
- An older hub ignores the unknown message type [A, verify against upstream
  `agent_ws`]. An older agent never sends it. Both directions stay compatible.

## 4. What is visible, by source

### 4.1 Linux (systemd sandbox, as `monitor-agent`)

| Item | Source | Readable under the sandbox? | Notes |
|---|---|---|---|
| OS name and version | `/etc/os-release` | yes (world-readable; `ProtectSystem` is read-only, not hidden) [C] | |
| Kernel | `uname(2)` | yes | |
| Installed packages | Debian/Ubuntu `/var/lib/dpkg/status`; Alpine `/lib/apk/db/installed`; RPM `/var/lib/rpm/rpmdb.sqlite` (read-only SQLite) | yes, all world-readable by default [A] | name, version, architecture, source package only |
| Package change time | mtime of `/var/lib/dpkg/info/<pkg>.list`; apk / rpm install times from their databases | yes [A] | used to tell installed from running (§5) |
| Owning package of a file | `/var/lib/dpkg/info/*.list`, apk db file lists, rpmdb | yes [A] | maps a service binary to its package |
| systemd units, enabled | unit files in `/usr/lib/systemd/system`, `/etc/systemd/system` and their `*.wants/` links | yes [A] | **only** `Description=`, `ExecStart=`'s **first word (the binary path)**, `Type=`. Arguments, `Environment*`, `User=` and credentials directives are never parsed out |
| systemd units, running | cgroup tree `/sys/fs/cgroup/system.slice/<unit>.service` with a non-empty `cgroup.procs` | yes [A] | no D-Bus client needed |
| Process start time | `/proc/<pid>/stat` field 22, for pids listed in a unit's `cgroup.procs` | yes unless `/proc` is mounted `hidepid` [A] | start time only; **`cmdline`, `environ`, `exe` and `maps` are never read** |
| Docker / Podman containers | — | **no**: the socket is `root:docker`, and `/var/lib/docker` is root-only [C] | Skipped and shown as 不可见. Running container cgroups (`docker-<id>.scope`) may give a count and short ids, labelled 未验证, with no images |
| Rootless containers of other users | — | no (`ProtectHome=yes`) | skipped |
| Listening ports | `/proc/net/tcp`, `/proc/net/tcp6` | yes [A] | port and owning unit (by inode → pid → cgroup), no remote addresses. Optional, off by default |

### 4.2 Linux (OpenRC, as `monitor-agent`)

- No sandbox, but the same rule: only the fixed files above.
- **Services** are the scripts in `/etc/init.d`. A service is **running** if
  `/run/openrc/started/<name>` exists, and **enabled** from the
  `/etc/runlevels/*/` links [A].
- **Binary path:** `command=` in the init script, its literal first value
  only. A value built from variables is recorded as 未验证.

### 4.3 Windows (LocalService)

| Item | Source | Visible to LocalService? |
|---|---|---|
| OS edition, version, build | registry `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion` | yes [A] |
| Installed programs | registry `...\Windows\CurrentVersion\Uninstall`, both 64- and 32-bit views | yes [A] |
| Installed updates (KB) | WMI `Win32_QuickFixEngineering` or the update history API | to verify [A] |
| Services: name, state, start type, binary path | Service Control Manager `EnumServicesStatusEx` and `QueryServiceConfig` | yes for most services; refused ones are skipped [A] |
| Version of a service binary | the PE version resource of the file named in the service config | yes where the file is readable [A] |
| Running processes of other accounts | `OpenProcess` | mostly **no**; not attempted |
| Docker Desktop / containers | named pipe `docker_engine` | **no** (`docker-users` group); skipped |

The fixed list of registry keys and APIs lives in the agent. The panel shows
which categories were 不可见 on each node.

## 5. Installed, running and unverified versions

Every discovered item has a version and one of these states:

| State | Meaning | How it is established |
|---|---|---|
| **已安装 (installed)** | The package database or the Windows registry says this version is installed | §4 package and program sources |
| **运行中 (running), verified** | A running service whose binary belongs to this package, started **after** the package last changed: it runs the installed version | binary path → owning package; process start time ≥ package change time (Linux); service running and its binary's file version = registry version (Windows) |
| **可能未重启 (stale running)** | Running, but started **before** the package last changed: it may still run the old code | the same check, failed |
| **未验证 (unverified)** | A version that is not confirmed: a binary outside any package, a variable `command=`, container ids without images, or manual entries | shown with its source |
| **不可见 (unavailable)** | This category could not be read on this node | the reason, for example "Docker socket not accessible" |

**Upgrade verification:** an upgrade counts as verified only when the
**running** state reaches the fixed version. "Installed" alone shows
「已安装，待重启」. A tag, a manual note or the absence of a report never counts.

## 6. Manual supplementation

What discovery cannot see is added by hand, building on Phase 7's 服务清单:

- Each entry: name, optional version, source (手动), optional link to a
  discovered item (for example "runs in Docker, image `vaultwarden/server@sha256:…`"),
  and a note.
- **Manual entries are always 未验证.** Discovery never overwrites them.
- When discovery later finds a matching item, the panel offers to link the
  two; it does not merge them silently.
- **Container images:** when the Docker socket is not visible, the
  administrator can enter the image reference and its **digest**. The panel
  explains how to read it on the host themselves
  (`docker inspect --format '{{index .RepoDigests 0}}' <container>`).
  Matching then uses that digest, still labelled 手动.

## 7. Hub storage [R]

History is append-heavy and needs tables, which the `setting` table does not
suit. The upstream `SCHEMA_VERSION` must not be bumped (`AGENTS.md`).

- **[R]** A separate SQLite file next to `monitor.db` (`inventory.db`), owned by
  the fork, with its own `user_version`. It gets its own entry in 数据 → 备份,
  and older builds ignore it on rollback.
- Tables:
  - `inv_snapshot(node, ts, hash)`
  - `inv_item(snapshot, kind, name, version, state, source, extra)`
  - `inv_change(node, ts, kind, name, from, to)`
  - `inv_manual(node, …)`
- An identical report only refreshes `last_seen`.

## 8. Advisory matching [R]

Done on the hub, opt-in, and fetched like the Phase 7.1 exchange rates:
- fixed HTTPS addresses;
- validated, size-bounded responses;
- cached, last-known-good.

| Kind | Source |
|---|---|
| Debian / Ubuntu / Alpine / RHEL packages | Debian Security Tracker JSON, Ubuntu OVAL/USN, Alpine secdb, Red Hat OVAL: downloaded whole and matched locally with each distribution's version ordering |
| Windows | Microsoft Security Update Guide (CVRF) by build and KB |
| Language ecosystems and container images entered by hand | OSV.dev. Only package names and versions are sent, never node names. Downloaded OSV data is preferred where available |
| Scanners | Trivy or Grype, run by the administrator elsewhere. Their JSON report is uploaded through the panel and attached to a node. The agent never runs a scanner |

Each finding:
- links to its source;
- states which version state it is based on (installed, running, unverified);
- is advisory only, so nothing is upgraded.

## 9. Read-only API for the owner's AI security assistant

Kept from the first design:

- **Scoped token:** created in the panel and shown once. Scopes are
  `inventory:read` and optionally `findings:read`, optionally limited to a
  node group.
  - Stored hashed and revocable. Expires by default (proposed 90 days).
  - **Not** an admin session. It cannot read settings, node tokens, asset
    records, payments or notes, and cannot write anything.
- **Endpoints:**
  - `GET /api/inventory/export`: per node, every item with its version, state
    and source, plus manual entries.
  - `GET /api/inventory/changes?since=`: the history.
  - `GET /api/inventory/findings`: advisories with their basis.
- Rate limited per token. Calls are logged by token name, never value.
  Optional node-name aliases for the export.
- No endpoint lets the assistant trigger collection, run anything or change a
  node.

## 10. Resource budget on small VPS [A → measure]

Discovery runs inside the agent under its `MemoryMax=64M`. Proposed budget:

- **Linux:** one pass every 6 hours, reading the package database once (about
  1–3 MB for 500–2,000 dpkg packages). Targets: under 0.5 s of CPU and under
  8 MB of extra peak memory, freed after the pass, measured on a 1 vCPU / 512 MB
  Debian 12 host and on Alpine 3.20. Nothing runs between passes.
- **Windows:** registry and SCM enumeration under 1 s, measured on Server
  2022 in the existing `custom-windows-e2e` runner.
- **Report:** under 50 kB gzip-equivalent for about 600 packages. Unchanged
  reports send only a hash.

## 11. Rollout, each step reviewed separately

1. Owner decision on §3.1 (Linux agent path).
2. Windows discovery in the fork's Windows agent: OS, programs, services,
   binary versions, and the installed / running / unverified states.
3. Hub storage, panel view, manual entries, history.
4. Linux discovery, through whichever path §3.1 chose: OS, packages, units,
   running state.
5. Advisory matching from downloaded feeds, then OSV, then scanner upload.
6. Scoped assistant token and export.
