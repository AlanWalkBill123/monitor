/// <reference types="node" />
// Enhanced fork: Windows commands and update rules.
import assert from "node:assert/strict"
import { outdatedAgents } from "./api.ts"
import { isWindows, linuxNodes, outdatedWindows, psQuote, windowsInstallCommand, windowsUninstallCommand, windowsUpgradeCommand } from "./windows.ts"

const site = "https://monitor.example.com"
const token = "0123456789abcdef".repeat(4)

assert.equal(
  windowsInstallCommand(site, token, undefined),
  "[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor 3072; "
    + `& ([scriptblock]::Create((irm 'https://monitor.example.com/install.ps1'))) -Server 'https://monitor.example.com' -Token '${token}'`,
)
assert.match(windowsInstallCommand(site, token, 5), / -Interval 5$/)
assert.match(windowsUpgradeCommand(site), / -Server 'https:\/\/monitor\.example\.com' -Upgrade$/)
assert.doesNotMatch(windowsUpgradeCommand(site), /-Token/, "an upgrade carries no credential")
assert.match(windowsUninstallCommand(site), /install\.ps1'\)\)\) -Uninstall$/)
// Only for an https domain entry, as the Linux commands.
for (const bad of ["http://monitor.example.com", "https://127.0.0.1", "https://localhost"]) {
  assert.equal(windowsInstallCommand(bad, token, undefined), "", bad)
  assert.equal(windowsUpgradeCommand(bad), "", bad)
}

// Quoting: nothing inside single quotes expands, and every quote form is doubled.
assert.equal(psQuote("a'b"), "'a''b'")
assert.equal(psQuote("a’b"), "'a’’b'")
assert.equal(psQuote("$(Remove-Item x)"), "'$(Remove-Item x)'")

// Platforms and updates: a Windows node is never measured against the Linux release.
const node = (os: string, agent_version: string) => ({ os, agent_version })
const nodes = [
  node("Debian GNU/Linux 12 (bookworm)", "1.2.0"),
  node("Windows Server 2022 Datacenter 21H2", "1.3.0.1"),
  node("Windows 11 Pro 24H2", "1.3.0.0"),
  node("Windows Server 2019 Standard", ""),
]
assert.equal(isWindows(nodes[1]), true)
assert.equal(isWindows(nodes[0]), false)
assert.deepEqual(linuxNodes(nodes), [nodes[0]])
assert.deepEqual(outdatedAgents(linuxNodes(nodes), "1.3.1"), [nodes[0]], "the Linux upgrade list holds Linux nodes only")
assert.deepEqual(outdatedWindows(nodes, "1.3.0.1"), [nodes[2]])
assert.deepEqual(outdatedWindows(nodes, "1.3.0.2"), [nodes[1], nodes[2]])
// The Windows version reads as newer than the Linux release it is built on.
assert.deepEqual(outdatedAgents([node("Windows", "1.3.0.1")], "1.3.0"), [])

console.log("windows tests passed")
