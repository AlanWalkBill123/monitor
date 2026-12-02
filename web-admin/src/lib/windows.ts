// Enhanced fork: the Windows agent's commands and update rules.
//
// Relative imports with extensions, so `node` can run the tests directly.
import { behind, type Node, provisioningSite } from "./api.ts"

/** The Windows agent reports its product name as `os`: "Windows Server 2022 Datacenter 21H2". */
export const isWindows = (n: Pick<Node, "os">) => n.os.startsWith("Windows")

/** Nodes running the official Linux agent, which its update rules and commands apply to. */
export const linuxNodes = <T extends Pick<Node, "os">>(nodes: T[]) => nodes.filter((n) => !isWindows(n))

/** Windows nodes behind the agent this hub bundles. One not yet reported has no version and is left out. */
export function outdatedWindows<T extends Pick<Node, "os" | "agent_version">>(nodes: T[], bundled: string): T[] {
  return nodes.filter((n) => isWindows(n) && n.agent_version !== "" && behind(n.agent_version, bundled))
}

/**
 * A PowerShell single-quoted string. Inside one only the quote itself is
 * special, written twice, and PowerShell also takes the typographic quotes
 * U+2018 to U+201B for it.
 */
export function psQuote(s: string): string {
  return `'${s.replace(/['‘’‚‛]/g, "$&$&")}'`
}

// One line for an elevated PowerShell (5.1 or 7): TLS 1.2 switched on for this
// process alone, then the hub's install.ps1 run as a script block, which the
// execution policy does not govern and which writes no file. Offered only for
// an https domain entry, as the Linux commands are.
function psCommand(site: string, args: string[]): string {
  site = provisioningSite(site)
  return site
    ? "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072; "
        + `& ([scriptblock]::Create((irm ${psQuote(`${site}/install.ps1`)}))) ${args.join(" ")}`
    : ""
}

const serverArg = (site: string) => ["-Server", psQuote(provisioningSite(site))]

export function windowsInstallCommand(site: string, token: string, seconds: number | undefined): string {
  const interval = seconds === undefined ? [] : ["-Interval", String(Math.trunc(seconds))]
  return psCommand(site, [...serverArg(site), "-Token", psQuote(token), ...interval])
}

/** Carries no token: the machine keeps its own configuration. */
export const windowsUpgradeCommand = (site: string) => psCommand(site, [...serverArg(site), "-Upgrade"])

export const windowsUninstallCommand = (site: string) => psCommand(site, ["-Uninstall"])
