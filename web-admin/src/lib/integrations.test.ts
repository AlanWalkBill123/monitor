/// <reference types="node" />
// Enhanced fork (Phase 12): 外部接入 wording and derivations.
import assert from "node:assert/strict"

import { baseUrl, daysLeft, draftError, nodeSummary, recipes, sensitive, SCOPE, type Config, type Draft } from "./integrations.ts"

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
assert.equal(baseUrl(cfg(""), "0.0.0.0:28082"), "http://<Hub 的 NetBird IP>:28082")
assert.equal(baseUrl(cfg("http://100.64.1.2:28082"), "0.0.0.0:28082"), "http://100.64.1.2:28082")

// recipes reference the token through an environment variable, never inline
for (const a of ["claude_code", "codex", "grok_cli", "script"]) {
  const r = recipes(a, "http://100.64.1.2:28082")
  assert.ok(r.length > 0, a)
  for (const { text } of r) assert.ok(!/mai_[A-Za-z0-9_-]{8}/.test(text), `${a}: ${text}`)
}
assert.ok(recipes("claude_code", "http://h:1")[0].text.includes("${MONITOR_AI_TOKEN}"))
// cloud assistants get no private recipe: they cannot reach NetBird
assert.deepEqual(recipes("chatgpt", "http://h:1"), [])
assert.deepEqual(recipes("grok_bot", "http://h:1"), [])

console.log("integrations: ok")
