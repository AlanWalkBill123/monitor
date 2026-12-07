/// <reference types="node" />
// Enhanced fork: resource assessments, protections and their savings.
import assert from "node:assert/strict"
import { assess, DEFAULT_CONFIG as C, headroom, type NodeAnalysis, rate, type Stats, summarizeAnalysis } from "./analysis.ts"
import { type Core, economics, EMPTY_LISTED, type ListedProject, type Rates } from "./assets.ts"

const R: Rates = { base: "USD", manual: [], quotes: { EUR: { rate: 1, date: "2027-03-01" }, USD: { rate: 1.25, date: "2027-03-01" }, CNY: { rate: 9, date: "2027-03-01" } }, provider: "Frankfurter", today: "2027-03-02" }
const W = { since: 1_000_000, days: 30 }

const idle: Stats = {
  observed_minutes: 40_000, coverage: 0.93, first: 1_000_000, last: 3_500_000,
  cpu_avg: 1.5, cpu_p95: 4, cpu_peak: 60, mem_avg: 20, mem_p95: 25, mem_max_mean: 30,
  disk_used: 5e9, disk_growth_per_day: 0, rx_avg: 800, tx_avg: 900, rx_peak: 1e6, tx_peak: 1e6,
  rx_bytes: 1e9, tx_bytes: 1e9, capacity_changed: false,
}
const an = (s: Partial<Stats> = {}, extra: Partial<NodeAnalysis> = {}): NodeAnalysis =>
  ({ stats: { ...idle, ...s }, created_at: 0, cpu_cores: 2, mem_total: 2 * 2 ** 30, disk_total: 40e9, ...extra })
const node = { id: 1, name: "n1", online: true }
const billed = (price = 10, currency = "USD", cycle = "monthly") => ({ price, currency, billing_cycle: cycle })
const asset = (a: Partial<Core> = {}): Core => ({ ...EMPTY_LISTED, purposes: ["自用服务"], ...a })
const project = (amount: number, currency = "USD"): ListedProject => ({
  id: "p", name: "出租", counterparty: "", amount, currency, cycle: "monthly", due: null, anchor: null, lead: null,
  status: "active", notes: false, last_paid: null,
})
const run = (s: Partial<Stats> = {}, a: Partial<Core> = {}, b = billed(), extra: Partial<NodeAnalysis> = {}, n = node, cfg = C) => {
  const core = asset(a)
  return assess(n, an(s, extra), core, economics(b, core, R), cfg, W)
}

// ---- a genuinely idle paid node is proposed, with its savings ----
let r = run()
assert.equal(r.utilization, "low")
assert.equal(r.review, true)
assert.deepEqual(r.savings, { gross: 10, lost: 0, net: 10, complete: true })
assert.ok(r.reasons.some((x) => x.includes("长期低利用率")) && r.reasons.some((x) => x.includes("建议评估用途")))

// ---- low CPU alone is never enough ----
assert.notEqual(run({ mem_p95: 70 }).utilization, "low", "memory in use")
assert.notEqual(run({ cpu_avg: 8 }).utilization, "low", "average above the floor")
// A forwarding node: low CPU, real traffic.
r = run({ rx_avg: 200_000, tx_avg: 200_000 }, { purposes: ["中转机"] })
assert.notEqual(r.utilization, "low")
assert.equal(r.review, false)
assert.ok(r.reasons.some((x) => x.includes("网络活动较高") && x.includes("中转")), r.reasons.join())
// Missing network figures are not zero traffic.
assert.notEqual(run({ rx_avg: null, tx_avg: null }).utilization, "low")
// A resized machine: memory is not judged.
r = run({ capacity_changed: true })
assert.notEqual(r.utilization, "low")
assert.ok(r.reasons.some((x) => x.includes("调整过配置")))

// ---- insufficient history is never idle ----
r = run({ coverage: 0.4 })
assert.deepEqual([r.utilization, r.review], ["insufficient", false])
assert.ok(r.reasons[0].includes("覆盖 40%"))
r = run({ coverage: 0.1 }, {}, billed(), { created_at: 2_000_000 })
assert.ok(r.reasons.some((x) => x.includes("才添加")), "a new node says so")
r = run({ coverage: 0.5 }, {}, billed(), {}, { ...node, online: false })
assert.ok(r.tags.includes("offline") && r.reasons.some((x) => x.includes("不按 0")))
r = run({ observed_minutes: 0, coverage: 0, cpu_avg: null, cpu_p95: null })
assert.equal(r.utilization, "insufficient")
// The threshold is the configured one.
assert.equal(run({ coverage: 0.5 }, {}, billed(), {}, node, { ...C, min_coverage: 40 }).utilization, "low")

// ---- pressure ----
r = run({ cpu_p95: 85, cpu_avg: 50 })
assert.deepEqual([r.utilization, r.review], ["tight", false])
assert.ok(r.reasons[0].includes("CPU P95 85%"))
assert.equal(run({ mem_p95: 90 }).utilization, "tight")
assert.equal(run({ disk_used: 37e9 }).utilization, "tight", "92.5% disk")
r = run({ disk_used: 30e9, disk_growth_per_day: 1e9 })
assert.ok(r.pressure.some((x) => x.includes("10 天后写满")), r.pressure.join())
// Pressure is reported even when history is short; utilization stays insufficient.
r = run({ coverage: 0.2, disk_used: 39e9 })
assert.equal(r.utilization, "insufficient")
assert.equal(r.pressure.length, 1)

// ---- room ----
r = run({ cpu_p95: 30, cpu_avg: 12, mem_p95: 50 })
assert.equal(r.utilization, "roomy")
assert.ok(r.reasons[0].includes("不等于可安全分配"))
assert.equal(run({ cpu_p95: 55, cpu_avg: 30, mem_p95: 50 }).utilization, "normal")

// ---- protections: low utilization, but no review ----
for (const [a, b, why] of [
  [{ important: true }, billed(), "重要基础设施"],
  [{ purposes: ["备用资源"] }, billed(), "备用节点"],
  [{ intent: "drop" as const }, billed(), "不重复计算"],
  [{ free: true }, billed(0), "免费节点"],
  [{ projects: [project(12)] }, billed(), "已由回血覆盖"],
] as const) {
  r = run({}, a as Partial<Core>, b)
  assert.equal(r.utilization, "low")
  assert.equal(r.review, false, why)
  assert.equal(r.savings, null)
  assert.ok(r.reasons.some((x) => x.includes(why)), `${why}: ${r.reasons.join()}`)
}
r = run({}, {}, billed(), {}, node, { ...C, exclude: [1] })
assert.deepEqual([r.review, r.tags.includes("excluded")], [false, true])
// Unknown cost: no savings invented.
r = run({}, {}, billed(0))
assert.equal(r.review, false)
assert.ok(r.reasons.some((x) => x.includes("补全计费信息")))
// Unclassified is proposed, with a call for human review.
r = run({}, { purposes: [] })
assert.equal(r.review, true)
assert.ok(r.reasons.some((x) => x.includes("需要人工确认")))
// Partly recovered: the recovery lost is shown.
r = run({}, { projects: [project(3)] })
assert.deepEqual(r.savings, { gross: 10, lost: 3, net: 7, complete: true })
// Costs in another currency convert; without a rate, the savings are incomplete, not 1:1.
r = run({}, {}, billed(90, "CNY"))
assert.equal(Math.round(r.savings!.net! * 100) / 100, 12.5)
r = run({}, {}, billed(1000, "JPY"))
assert.deepEqual([r.review, r.savings!.complete, r.savings!.net], [true, false, null])

// ---- final edge cases ----
// Offline now, but with enough history: never proposed without a status check.
r = run({}, {}, billed(), {}, { ...node, online: false })
assert.deepEqual([r.utilization, r.review, r.savings], ["low", false, null])
assert.ok(r.reasons.some((x) => x.includes("先确认节点状态")))
// A burst the hourly P95 hides is named in the reasons.
r = run({ cpu_peak: 97 })
assert.equal(r.utilization, "low")
assert.ok(r.reasons.some((x) => x.includes("CPU 峰值 97%") && x.includes("平滑")), r.reasons.join())
assert.ok(!run({ cpu_peak: 40 }).reasons.some((x) => x.includes("CPU 峰值")), "a modest peak is not called out")
// Unclassified stays a review for a human, never a recommendation to cancel.
r = run({}, { purposes: [] })
assert.ok(r.review && r.reasons.some((x) => x.includes("人工确认")) && !r.reasons.some((x) => x.includes("取消")))

// ---- summary ----
const s = summarizeAnalysis([
  run(),
  run({}, { projects: [project(3)] }),
  run({}, {}, billed(1000, "JPY")),
  run({ coverage: 0.2 }),
  run({ cpu_p95: 90 }),
  run({}, { important: true }),
])
assert.deepEqual(
  [s.total, s.enough, s.low, s.tight, s.insufficient, s.review, s.reviewNet, s.reviewGross, s.reviewLost, s.reviewIncomplete],
  [6, 5, 4, 1, 1, 3, 17, 20, 3, 1],
)

// ---- headroom, an estimate ----
const h = headroom(an({ cpu_p95: 25, mem_p95: 50, disk_used: 10e9, disk_growth_per_day: 1e9 }))
assert.deepEqual([h.cores, h.mem, h.disk, h.diskDays], [1.5, 2 ** 30, 30e9, 30])
assert.equal(headroom(an({ capacity_changed: true })).mem, null)
assert.equal(rate(10_240), "10.0 KB/s")
assert.equal(rate(512), "512 B/s")

console.log("analysis tests passed")
