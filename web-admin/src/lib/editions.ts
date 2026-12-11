// Enhanced fork (Phase 11.1): the three agent editions the panel installs and
// updates -- the official Linux agent, Linux 增强版 (the custom Linux edition)
// and the Windows agent -- and the commands for each.
//
// Relative imports with extensions, so `node` can run the tests directly, and
// scripts/custom-lifecycle-e2e.sh can print the exact commands the panel shows.
import { behind, provisioningSite } from "./api.ts"

export type Edition = "linux" | "enhanced" | "windows"
/** What the hub knows of a node's agent: an edition, or why it cannot say. */
export type NodeEdition = Edition | "new" | "unknown"
/** One node's row of `/api/exposure`: whether its agent has said hello since custom.8, and the edition it named. */
export type Hello = { known: boolean; edition: string }

/**
 * A node's edition, from what its agent says, never from its version number:
 * Windows by the system it reports, the two Linux editions by the edition
 * named in the hello. A node that never reported is new; one that has not said
 * hello since this hub learnt editions, or names another edition (a test
 * build), is unknown.
 */
export function editionOf(n: { os: string; agent_version: string }, hello: Hello | undefined): NodeEdition {
  if (n.os.startsWith("Windows")) return "windows"
  if (!hello?.known) return n.agent_version ? "unknown" : "new"
  if (hello.edition === "custom-linux") return "enhanced"
  if (hello.edition === "") return "linux"
  return "unknown"
}

/** The tab the install dialog opens on: the node's own edition, or the administrator's preference for a new one. */
export function initialTab(e: NodeEdition, preferred: Edition): Edition {
  return e === "new" || e === "unknown" ? preferred : e
}

export const EDITIONS: Edition[] = ["linux", "enhanced", "windows"]
export const EDITION_LABEL: Record<Edition, string> = { linux: "Linux", enhanced: "Linux 增强版", windows: "Windows" }
export const isEdition = (v: unknown): v is Edition => typeof v === "string" && (EDITIONS as string[]).includes(v)

export type Source = "hub" | "github"

/**
 * The line the 「Linux 增强版」 tab shows. It is data, not a command: the
 * owner's own bootstrap (scripts/custom-linux/bootstrap.sh in the agent
 * repository, kept by the owner) reads it, checks every word, and executes
 * nothing of it. `server` is the provisioning address, as in every install
 * command; `version` is what the chosen source serves.
 */
export function enhancedLine(server: string, token: string, source: Source, version: string,
  interval?: number, iface?: string): string {
  if (!server || !token || !version) return ""
  const words = ["monitor-enhanced", `server=${server}`, `token=${token}`, `source=${source}`, `version=${version}`]
  if (interval !== undefined) words.push(`interval=${interval}`)
  if (iface !== undefined) words.push(`iface=${iface}`)
  return words.join(" ")
}

export function enhancedInstallLine(site: string, token: string, source: Source, version: string,
  interval?: number, iface?: string): string {
  return enhancedLine(provisioningSite(site), token, source, version, interval, iface)
}

/** Single-quoted for any POSIX shell (and fish): a quote inside is closed, escaped and reopened. */
export const shellQuote = (s: string) => `'${s.replaceAll("'", `'\\''`)}'`

/**
 * The 「Linux 增强版」 tab's installation command, one paste in a root shell, as
 * the official tab's (Phase 11.1.1). Since Phase 11.1.2 it runs this hub's
 * one-command script (`/agent/custom/oneclick.sh`, rendered with the release
 * the hub pins) with the line above as its argument, after checking the
 * download against the SHA-256 the hub reports: a truncated or altered
 * transfer is refused before anything runs. The script anchors a first install
 * on the pinned manifest hash, has an installed Linux 增强版 agent verify the
 * release before any downloaded code runs, lets the release's own verifier
 * check its signature, and only then runs its installer. It needs no OpenSSL.
 * `version` is the pinned release, from either source.
 *
 * This trusts the hub, as the official command trusts it for install.sh. A
 * hub that is itself compromised could serve another script and write its hash
 * here; the owner's independently kept bootstrap with the line alone
 * (独立可信安装) does not depend on the hub.
 *
 * Everything runs under `sh -c`, whatever the root shell: the script is read
 * whole before the check, then run as `sh -c` text, never fed on standard
 * input, and nothing is left in the shell afterwards. The program holds no
 * single quote, and the download address and the line are single-quoted
 * words, never program text.
 */
export function enhancedCommand(server: string, token: string, source: Source, version: string, scriptSha256: string,
  interval?: number, iface?: string): string {
  const line = enhancedLine(server, token, source, version, interval, iface)
  if (!line || !/^[0-9a-f]{64}$/.test(scriptSha256)) return ""
  const check = `b=$(cat) && [ "$(printf "%s\\n" "$b" | sha256sum | cut -d" " -f1)" = ${scriptSha256} ] || `
    + `{ echo "monitor-enhanced: 安装脚本下载或校验失败。未做任何更改" >&2; exit 1; }; `
    + `sh -c "$b" monitor-enhanced "$1"`
  // The address is quoted too: a URL host may hold `$`, `(`, `;`, `&` or a quote.
  return `curl -fsSL ${shellQuote(`${server}/agent/custom/oneclick.sh`)} | sh -c ${shellQuote(check)} sh ${shellQuote(line)}`
}

export function enhancedInstallCommand(site: string, token: string, source: Source, version: string, scriptSha256: string,
  interval?: number, iface?: string): string {
  return enhancedCommand(provisioningSite(site), token, source, version, scriptSha256, interval, iface)
}

/** The installer each custom node keeps from its last verified install. */
export const KEPT_INSTALLER = "/opt/monitor/custom/current/install-custom.sh"

/**
 * The common update command for Linux 增强版 nodes. It runs only the installer
 * already on the machine, which downloads the release from the source, has the
 * installed agent verify it with its own keys, and refuses a downgrade or an
 * edition change. On a machine without the edition it says where to go instead.
 */
export function enhancedUpgradeCommand(source: Source, version: string): string {
  if (!version) return ""
  return `if [ -f ${KEPT_INSTALLER} ]; then sh ${KEPT_INSTALLER} --upgrade --from ${source} --version ${version}; `
    + "else echo '本机未安装 Linux 增强版：更新命令不更换版本，请用节点「安装」里「Linux 增强版」页的命令' >&2; fi"
}

/**
 * The official agent's update command, refusing a Linux 增强版 machine: run
 * there, install.sh would replace the edition with the official agent. The
 * official agent has no `version` command and refuses it at once.
 */
export function guardOfficial(command: string): string {
  return command && "if /opt/monitor/monitor-agent version 2>/dev/null | grep -q custom-linux; then "
    + "echo '本机运行 Linux 增强版：官方 agent 的更新命令不更换版本，请用「更新」里「Linux 增强版」页的命令' >&2; "
    + `else ${command}; fi`
}

/** Where each node stands against one version of its own edition. */
export type Tally<T> = { current: T[]; outdated: T[]; ahead: T[]; unknown: T[]; offline: number }

export function tally<T extends { agent_version: string; online?: boolean }>(nodes: T[], target: string): Tally<T> {
  const t: Tally<T> = { current: [], outdated: [], ahead: [], unknown: [], offline: 0 }
  for (const n of nodes) {
    if (!n.online) t.offline++
    if (!target || !/^\d+(\.\d+)+$/.test(n.agent_version)) t.unknown.push(n)
    else if (behind(n.agent_version, target)) t.outdated.push(n)
    else if (behind(target, n.agent_version)) t.ahead.push(n)
    else t.current.push(n)
  }
  return t
}
