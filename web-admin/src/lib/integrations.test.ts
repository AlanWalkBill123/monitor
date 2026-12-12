/// <reference types="node" />
// Enhanced fork (Phase 12): 外部接入 wording and derivations.
import assert from "node:assert/strict"

import { baseUrl, daysLeft, draftError, hostProblem, isIpLiteral, nodeSummary, recipes, sensitive, SCOPE, type Config, type Draft } from "./integrations.ts"

const draft = (over: Partial<Draft>): Draft => ({
  name: "laptop", assistant: "claude_code", protocols: ["mcp"], nodes: { mode: "all", ids: [], groups: [] },
  scopes: ["monitor.status"], days: 90, rate: 60, ...over,
})

// nodes must be chosen explicitly: nothing is pre-selected
assert.equal(draftError(draft({ nodes: { mode: "", ids: [], groups: [] } }), 90), "请明确选择节点范围：全部、指定节点或按分组")
assert.equal(draftError(draft({ nodes: { mode: "ids", ids: [], groups: [] } }), 90), "请选择节点")
assert.equal(draftError(draft({ nodes: { mode: "groups", ids: [], groups: [] } }), 90), "请选择分组")
assert.equal(draftError(draft({}), 90), null)
assert.equal(draftError(draft({ days: 91 }), 90), "有效期需在 1–90 天之间")
assert.equal(draftError(draft({ scopes: [] }), 90), "请至少选择一项数据范围")
assert.equal(draftError(draft({ protocols: [] }), 90), "请至少选择 REST API 或 MCP")

// the three sensitive scopes, and only those
assert.deepEqual(sensitive(Object.keys(SCOPE)), ["monitor.finance", "monitor.addresses", "monitor.notes"])

assert.equal(nodeSummary({ mode: "all", ids: [], groups: [] }, 13), "全部 13 个（含以后新增）")
assert.equal(nodeSummary({ mode: "groups", ids: [], groups: ["HK", "JP"] }, 13), "分组 HK、JP")
assert.equal(daysLeft(100 + 86_400 * 2 + 1, 100), 3)
assert.equal(daysLeft(50, 100), 0)

const cfg = (base_url: string) => ({ base_url } as Config)
assert.equal(baseUrl(cfg(""), "0.0.0.0:28082"), "http://<Hub 地址>:28082")
assert.equal(baseUrl(cfg("https://monitor.example.com"), "0.0.0.0:28082"), "https://monitor.example.com")
assert.equal(baseUrl(cfg("http://[2001:db8::5]:28082"), "[::]:28082"), "http://[2001:db8::5]:28082")

// the Host check, as the hub applies it: IP literals pass, names must be listed
const hosts = (base_url: string, allowed_hosts: string[]) => ({ base_url, allowed_hosts } as Config)
assert.ok(isIpLiteral("192.0.2.5") && isIpLiteral("2001:db8::5") && !isIpLiteral("999.1.1.1") && !isIpLiteral("example.com"))
assert.equal(hostProblem(hosts("http://192.0.2.5:28082", [])), null)
assert.equal(hostProblem(hosts("http://[2001:db8::5]:28082", [])), null)
assert.equal(hostProblem(hosts("https://monitor.example.com", ["monitor.example.com"])), null)
assert.equal(hostProblem(hosts("https://Monitor.Example.com", ["monitor.example.com:443"])), null)
assert.match(hostProblem(hosts("https://monitor.example.com", []))!, /不在「允许的主机名」中/)
assert.equal(hostProblem(hosts("", [])), null)

// recipes reference the token through an environment variable, never inline
for (const a of ["claude_code", "codex", "grok_cli", "script", "grok_bot", "xai_api"]) {
  const r = recipes(a, "https://monitor.example.com")
  assert.ok(r.length > 0, a)
  for (const { text } of r) assert.ok(!/mai_[A-Za-z0-9_-]{8}/.test(text), `${a}: ${text}`)
}
assert.ok(recipes("claude_code", "http://h:1")[0].text.includes("${MONITOR_AI_TOKEN}"))
// static-token MCP for xAI; OAuth-only apps get no recipe yet
assert.ok(recipes("grok_bot", "https://h")[0].text.includes('"server_url": "https://h/mcp"'))
assert.deepEqual(recipes("chatgpt", "http://h:1"), [])

console.log("integrations: ok")
