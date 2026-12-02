Second enhanced Monitor Hub release, still based on upstream **monitor-probe/monitor v1.6.0**. It adds native Windows agent support.

## Upstream functionality (unchanged)

- Same schema and settings as v1.6.0 and v1.6.0-custom.1.
- The official Linux agent's install, upgrade and signature-verified download are untouched.
- The public status page and its themes are not modified.

## New in this release

- **Windows agent, bundled.** The hub carries the Windows agent `custom-v1.3.0.1`, pinned by SHA-256 and by its GitHub build-provenance attestation, and serves it itself. Windows machines need no GitHub access.
- **One-command install.** The node install dialog gets a Linux / Windows choice. The Windows command runs in an elevated PowerShell (5.1 or 7) and does everything in one go:
  - downloads the agent and verifies its SHA-256
  - installs a Windows Service under LocalService, with protected files
  - reports success once the agent has connected
- **Updates and uninstall by platform.** The update page compares Windows nodes against the bundled Windows agent and offers them a Windows upgrade command; they never get the Linux shell command. Deleting a Windows node shows the Windows uninstall command.
- **Hub upgrade note.** The update page reminds that this hub upgrades to the enhanced image, not the official one.

## Carried over from v1.6.0-custom.1

- dashboard and renewal management
- 已过期 / 即将到期 filters
- the switch for automatic expiry extension
- the overdue section in the daily digest

## Upgrade

From `v1.6.0-custom.1`: change the image tag to `v1.6.0-custom.2` and run `docker compose pull && docker compose up -d`. No migration.

From official v1.6.0: follow `custom/DEPLOYMENT.md` (back up, swap the image, verify).

## Rollback

- To custom.1 or to official v1.6.0: put the previous image tag back.
- Windows agents keep reporting, but those versions offer no Windows commands and list Windows nodes among the Linux agents on the update page.
- An official image also restores automatic expiry extension.

## Known limitations

- Windows agent: x86-64 only, Windows 10 / Server 2016 or later.
- `load` on Windows is an approximation.
- CI covers Hyper-V guests only; see the agent's `custom/WINDOWS.md`.
- Windows nodes cannot use batch registration (批量添加) yet; add them one by one.
