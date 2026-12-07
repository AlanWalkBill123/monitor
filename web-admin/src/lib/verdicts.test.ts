/// <reference types="node" />
// Enhanced fork: the cases the hub's src/verdict.rs runs too. Both must reach
// the answers in custom/fixtures/verdicts.json; a rule changed on one side
// fails here or there until it is changed on both.
import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { assess, DEFAULT_CONFIG } from "./analysis.ts"
import { economics, summarize } from "./assets.ts"
import { assessNet, DEFAULT_NET_CONFIG } from "./network.ts"

const f = JSON.parse(readFileSync(new URL("../../../custom/fixtures/verdicts.json", import.meta.url), "utf8"))
const close = (a: number | null, b: number | null, what: string) =>
  assert.ok(a === null ? b === null : b !== null && Math.abs(a - b) < 1e-6, `${what}: ${a} vs ${b}`)

for (const c of f.economics) {
  const e = economics(c.node, c.asset, f.rates)
  assert.equal(e.status, c.expect.status, c.name)
  close(e.costBase, c.expect.costBase, `${c.name} cost`)
  close(e.recoveryBase, c.expect.recoveryBase, `${c.name} recovery`)
  close(e.net, c.expect.net, `${c.name} net`)
  assert.deepEqual(e.missing, c.expect.missing, c.name)
}
const u = summarize(f.economics.map((c: { node: object }, i: number) => ({ id: i, ...c.node })), Object.fromEntries(f.economics.map((c: { asset: object }, i: number) => [i, c.asset])), f.rates).unified
close(u.cost, f.totals.cost, "totals cost")
close(u.recovery, f.totals.recovery, "totals recovery")
assert.equal(u.counted, f.totals.counted)
assert.deepEqual(DEFAULT_CONFIG, f.resourceConfig, "resource defaults in step with the hub's")
for (const c of f.resources) {
  const e = economics(c.node, c.asset, f.rates)
  const v = assess({ id: 1, name: "n", online: c.online }, { stats: c.stats, created_at: 0, cpu_cores: 2, mem_total: 2 ** 31, disk_total: 4e10 }, c.asset, e, DEFAULT_CONFIG, { since: 0, days: 30 })
  assert.equal(v.utilization, c.expect.utilization, c.name)
  assert.equal(v.review, c.expect.review, c.name)
  close(v.savings && v.savings.complete ? v.savings.net : null, c.expect.net, `${c.name} saving`)
}
assert.deepEqual(DEFAULT_NET_CONFIG, f.netConfig, "network defaults in step with the hub's")
for (const c of f.networks) assert.deepEqual(assessNet(c.result, "all", DEFAULT_NET_CONFIG, 60).flags, c.expect, c.name)

console.log("verdict parity tests passed")
