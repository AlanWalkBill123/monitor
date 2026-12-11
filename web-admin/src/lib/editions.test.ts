/// <reference types="node" />
// Enhanced fork (Phase 11.1): editions, the 增强版 line and the update commands.
import assert from "node:assert/strict"
import { editionOf, enhancedCommand, enhancedInstallCommand, enhancedInstallLine, shellQuote, enhancedLine, enhancedUpgradeCommand, guardOfficial, initialTab, tally } from "./editions.ts"

const site = "https://monitor.example.com"
const token = "0123456789abcdef".repeat(4)

// Editions come from the hello, never from the number: Windows and Linux 增强版
// both report four-part versions.
const known = (edition: string) => ({ known: true, edition })
assert.equal(editionOf({ os: "Windows Server 2025", agent_version: "1.3.0.2" }, undefined), "windows")
assert.equal(editionOf({ os: "Debian GNU/Linux 13", agent_version: "1.3.0.2" }, known("custom-linux")), "enhanced")
assert.equal(editionOf({ os: "Debian GNU/Linux 13", agent_version: "1.3.0" }, known("")), "linux")
assert.equal(editionOf({ os: "Debian GNU/Linux 13", agent_version: "1.3.0.1" }, undefined), "unknown", "four parts alone prove nothing")
assert.equal(editionOf({ os: "Debian GNU/Linux 13", agent_version: "1.3.0.1" }, known("custom-linux-test")), "unknown")
assert.equal(editionOf({ os: "", agent_version: "" }, undefined), "new")
assert.equal(editionOf({ os: "", agent_version: "" }, { known: false, edition: "" }), "new")
assert.equal(initialTab("new", "enhanced"), "enhanced")
assert.equal(initialTab("unknown", "windows"), "windows")
assert.equal(initialTab("linux", "enhanced"), "linux", "a known edition wins over the preference")

// The 增强版 line: data only, for an https domain entry, with what was chosen.
assert.equal(enhancedInstallLine(site, token, "hub", "1.3.0.2"),
  `monitor-enhanced server=https://monitor.example.com token=${token} source=hub version=1.3.0.2`)
assert.match(enhancedInstallLine(site, token, "github", "1.3.0.3", 5, "eth1,-docker0"), / source=github version=1\.3\.0\.3 interval=5 iface=eth1,-docker0$/)
assert.match(enhancedLine("https://h.example", token, "hub", "1.3.0.2", undefined, ""), / iface=$/, "'' clears the rules")
for (const bad of ["http://monitor.example.com", "https://127.0.0.1", "https://localhost"]) {
  assert.equal(enhancedInstallLine(bad, token, "hub", "1.3.0.2"), "", bad)
}
assert.equal(enhancedInstallLine(site, token, "hub", ""), "", "no version: no line, never a guess")
assert.doesNotMatch(enhancedInstallLine(site, token, "hub", "1.3.0.2"), /[;|&$`()<>]/, "nothing a shell would act on")
assert.doesNotMatch(enhancedInstallLine(site, token, "hub", "1.3.0.2"), /exposure|fingerprint/, "no remote setting, no trust anchor")

// Phase 11.1.2: the one-command installation, the hub's script checked by its hash.
const sha = "0b1c2d3e4f5a69788796a5b4c3d2e1f00f1e2d3c4b5a69788796a5b4c3d2e1f0"
const cmd = enhancedInstallCommand(site, token, "hub", "1.3.0.2", sha)
assert.equal(cmd,
  "curl -fsSL 'https://monitor.example.com/agent/custom/oneclick.sh' | sh -c "
  + `'b=$(cat) && [ "$(printf "%s\\n" "$b" | sha256sum | cut -d" " -f1)" = ${sha} ] || `
  + `{ echo "monitor-enhanced: 安装脚本下载或校验失败。未做任何更改" >&2; exit 1; }; `
  + `sh -c "$b" monitor-enhanced "$1"' sh `
  + `'monitor-enhanced server=https://monitor.example.com token=${token} source=hub version=1.3.0.2'`)
assert.ok(cmd.endsWith(`sh '${enhancedInstallLine(site, token, "hub", "1.3.0.2")}'`), "the line, as the advanced method shows it, as one argument")
assert.doesNotMatch(cmd, /bootstrap|openssl|sh -s/, "the hub's script, run as sh -c text, never on standard input")
assert.match(enhancedInstallCommand(site, token, "github", "1.3.0.2", sha, 5, ""), / 'monitor-enhanced .* source=github version=1\.3\.0\.2 interval=5 iface='$/)
for (const bad of ["", "55e5", sha.toUpperCase(), `${sha} ; reboot`]) {
  assert.equal(enhancedInstallCommand(site, token, "hub", "1.3.0.2", bad), "", `script hash ${bad}`)
}
assert.equal(enhancedInstallCommand("http://monitor.example.com", token, "hub", "1.3.0.2", sha), "", "https domain entries only")
assert.equal(enhancedInstallCommand(site, token, "hub", "", sha), "")
assert.equal(shellQuote("a'b"), `'a'\\''b'`)
assert.equal(enhancedCommand("https://h.example", "x'$(reboot)", "hub", "1.3.0.2", sha).split("sh 'monitor-enhanced")[1],
  ` server=https://h.example token=x'\\''$(reboot) source=hub version=1.3.0.2'`, "anything odd stays one quoted word")
// A URL host may hold shell syntax, and provisioningSite lets it through: the address is one quoted word too.
for (const host of ["a$(reboot).example.com", "a`reboot`.example.com", "a;reboot;.example.com", "a&reboot&.example.com", "a'b.example.com"]) {
  const c = enhancedInstallCommand(`https://${host}`, token, "hub", "1.3.0.2", sha)
  assert.ok(c.startsWith(`curl -fsSL ${shellQuote(`https://${host}/agent/custom/oneclick.sh`)} | sh -c '`), host)
}

// Update commands: one per edition, none switches editions.
assert.equal(enhancedUpgradeCommand("hub", "1.3.0.2"),
  "if [ -f /opt/monitor/custom/current/install-custom.sh ]; then sh /opt/monitor/custom/current/install-custom.sh --upgrade --from hub --version 1.3.0.2; "
  + "else echo '本机未安装 Linux 增强版：更新命令不更换版本，请用节点「安装」里「Linux 增强版」页的命令' >&2; fi")
assert.match(enhancedUpgradeCommand("github", "1.3.0.3"), /--from github --version 1\.3\.0\.3;/)
assert.equal(enhancedUpgradeCommand("hub", ""), "")
assert.doesNotMatch(enhancedUpgradeCommand("hub", "1.3.0.2"), /token|--first-install/)
const official = "curl -fsSL https://monitor.example.com/install.sh | sh -s -- --upgrade"
assert.equal(guardOfficial(official),
  "if /opt/monitor/monitor-agent version 2>/dev/null | grep -q custom-linux; then "
  + "echo '本机运行 Linux 增强版：官方 agent 的更新命令不更换版本，请用「更新」里「Linux 增强版」页的命令' >&2; "
  + `else ${official}; fi`)
assert.equal(guardOfficial(""), "")

// Each node against its own edition's version; unknown is never up to date.
const n = (agent_version: string, online = true) => ({ agent_version, online })
const t = tally([n("1.3.0.1"), n("1.3.0.2"), n("1.3.0.3"), n("", false), n("1.3.0.1", false)], "1.3.0.2")
assert.deepEqual([t.outdated.length, t.current.length, t.ahead.length, t.unknown.length, t.offline], [2, 1, 1, 1, 2])
const u = tally([n("1.3.0.2")], "")
assert.deepEqual([u.current.length, u.unknown.length], [0, 1], "no known target: unknown, not up to date")
assert.equal(tally([n("1.3.0.9")], "1.4.0.1").outdated.length, 1, "across an upstream change")
assert.equal(tally([n("1.10.0.1")], "1.9.0.4").ahead.length, 1, "numbers, not text")
console.log("editions: ok")
