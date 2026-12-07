/// <reference types="node" />
// Enhanced fork: network quality indicators and their thresholds.
import assert from "node:assert/strict"
import { assessNet, DEFAULT_NET_CONFIG as C, delta, type NetStats, type NodeResult, peakLabel, shared, worse } from "./network.ts"

const S = (s: Partial<NetStats> = {}): NetStats => ({
  attempts: 10_000, answered: 9_990, failed: 10, fail_rate: 0.1, min: 30, max: 120, p50: 40, p50_exact: true, mean: 42,
  p95: 50, spread: 10, hourly_p95: null, expected: 10_080, coverage: 99, online_minutes: 10_080, slice_minutes: 10_080,
  first: 0, last: 1, ...s,
})
const R = (r: Partial<NodeResult> = {}): NodeResult => ({
  all: S(), peak: S({ attempts: 1_680 }), off: S({ attempts: 8_400 }), cmp_hourly: true, cmp_available: true,
  recent: S(), previous: S(), recent_peak: S(), previous_peak: S(), series_since: null, approximate: false, ...r,
})
const has = (r: NodeResult, f: string, period: "all" | "peak" | "off" = "all") => assessNet(r, period, C, 60).flags.includes(f as never)

// ---- stable needs evidence ----
assert.deepEqual(assessNet(R(), "all", C, 60).flags, ["stable"])
// Hourly summaries alone: no single-connection P95, so only "no anomaly seen".
const hourly = S({ p50_exact: false, p95: null, spread: null, mean: null, hourly_p95: 45 })
assert.deepEqual(assessNet(R({ all: hourly }), "all", C, 60).flags, ["limited"])
// Little data is never stable.
let a = assessNet(R({ all: S({ attempts: 50, coverage: 5 }) }), "all", C, 60)
assert.deepEqual(a.flags, ["insufficient"])
assert.ok(a.reasons[0].includes("50 次"))
assert.deepEqual(assessNet(R({ all: S({ attempts: 0, coverage: 0, p50: null }) }), "all", C, 60).flags, ["insufficient"])

// ---- distance is not instability ----
assert.ok(!has(R({ all: S({ p50: 220, p95: 250, spread: 30 }) }), "volatile"), "far but steady: 30 ms is under 50% of 220")
assert.ok(has(R({ all: S({ p50: 40, p95: 90, spread: 50 }) }), "volatile"))
assert.ok(!has(R({ all: S({ p50: 4, p95: 12, spread: 8 }) }), "volatile"), "8 ms is 200% of 4 ms but under 20 ms")
assert.ok(has(R({ all: S({ p50_exact: false, p95: null, spread: null, hourly_p95: 90 }) }), "volatile"), "hourly medians moving")

// ---- failures: recorded failed ÷ recorded attempts, and enough of them ----
assert.ok(has(R({ all: S({ failed: 300, fail_rate: 3 }) }), "failures"))
assert.ok(!has(R({ all: S({ attempts: 120, failed: 3, fail_rate: 2.5 }) }), "failures"), "3 failures are too few to call")
a = assessNet(R({ all: S({ failed: 300, fail_rate: 3 }) }), "all", C, 60)
assert.ok(a.reasons.some((x) => x.includes("不等同于丢包")))

// ---- peak: absolute and relative, both periods with enough samples ----
assert.ok(has(R({ peak: S({ p50: 70, attempts: 1_680 }), off: S({ p50: 40 }) }), "peak"), "+30 ms, +75%")
assert.ok(!has(R({ peak: S({ p50: 210, attempts: 1_680 }), off: S({ p50: 200 }) }), "peak"), "+10 ms: under the absolute threshold")
assert.ok(!has(R({ peak: S({ p50: 220, attempts: 1_680 }), off: S({ p50: 200 }) }), "peak"), "+20 ms but only +10%")
assert.ok(!has(R({ peak: S({ p50: 8, attempts: 1_680 }), off: S({ p50: 2 }) }), "peak"), "+300% of a tiny baseline is still under 15 ms")
assert.ok(has(R({ peak: S({ fail_rate: 4, failed: 60, attempts: 1_680 }), off: S({ fail_rate: 0.5 }) }), "peak"), "failures up 3.5 points")
assert.ok(!has(R({ peak: S({ p50: 90, attempts: 20 }), off: S({ p50: 40 }) }), "peak"), "too few peak samples")
a = assessNet(R({ peak: S({ p50: 70, attempts: 1_680 }), off: S({ p50: 40 }) }), "all", C, 60)
assert.ok(a.reasons.some((x) => x.includes("不能据此认定运营商拥塞")))
assert.ok(!assessNet(R({ peak: S({ p50: 70 }), off: S({ p50: 40 }) }), "peak", C, 60).flags.includes("peak"), "judged in the all-day view only")

// A peak-hour rise alone does not also count as volatility.
a = assessNet(R({ all: S({ p50: 40, p95: 82, spread: 42 }), peak: S({ p50: 79, attempts: 1_680 }), off: S({ p50: 40, p95: 42, spread: 2 }) }), "all", C, 60)
assert.deepEqual(a.flags, ["peak"])
// Spiky outside the peak too: both.
a = assessNet(R({ all: S({ p50: 40, p95: 82, spread: 42 }), peak: S({ p50: 79, attempts: 1_680 }), off: S({ p50: 40, p95: 90, spread: 50 }) }), "all", C, 60)
assert.deepEqual(a.flags, ["peak", "volatile"])
assert.ok(a.reasons.some((x) => x.startsWith("非高峰时段")))

// ---- decline: same resolution both sides, comparison available ----
assert.ok(has(R({ recent: S({ p50: 80 }), previous: S({ p50: 40 }) }), "decline"))
assert.ok(!has(R({ recent: S({ p50: 80 }), previous: S({ p50: 40 }), cmp_available: false }), "decline"), "beyond retention: unavailable")
assert.ok(!has(R({ recent: S({ p50: 80 }), previous: S({ p50: 40, attempts: 10, coverage: 1 }) }), "decline"), "previous period incomplete")
a = assessNet(R({ recent: S({ p50: 80 }), previous: S({ p50: 40 }) }), "all", C, 60)
assert.ok(a.reasons.some((x) => x.includes("不能据此推断")))

// ---- offline and missing rounds are disclosed, not counted ----
a = assessNet(R({ all: S({ online_minutes: 5_000, attempts: 5_000, coverage: 50 }) }), "all", C, 60)
assert.ok(a.reasons.some((x) => x.includes("在线约 50%")) && a.flags.includes("insufficient"))
a = assessNet(R({ all: S({ attempts: 6_000, coverage: 60 }) }), "all", C, 60)
assert.ok(a.reasons.some((x) => x.includes("没有记录")), a.reasons.join())
// Approximation is said.
assert.ok(assessNet(R({ approximate: true }), "all", C, 60).reasons.some((x) => x.includes("近似")))

// ---- final edge cases ----
// Tail-only degradation at peak: P50 steady, P95 up.
a = assessNet(R({ peak: S({ p50: 40, p95: 120, attempts: 1_680 }), off: S({ p50: 40, p95: 50 }) }), "all", C, 60)
assert.ok(a.flags.includes("peak") && a.reasons.some((x) => x.includes("P95 从 50 ms 升到 120 ms") && x.includes("P50 基本不变")), a.reasons.join())
// Tail-only decline.
a = assessNet(R({ recent: S({ p50: 40, p95: 120 }), previous: S({ p50: 40, p95: 50 }) }), "all", C, 60)
assert.ok(a.flags.includes("decline"))
// Rare spikes the P95 cannot see.
a = assessNet(R({ all: S({ spikes: 200, answered: 9_990, max: 900 }) }), "all", C, 60)
assert.ok(a.flags.includes("volatile") && a.reasons.some((x) => x.startsWith("间歇性尖峰")), a.reasons.join())
assert.ok(!assessNet(R({ all: S({ spikes: 20, answered: 9_990 }) }), "all", C, 60).flags.includes("volatile"), "0.2% is under 1%")
// Peak degradation does not hide spikes outside the peak.
a = assessNet(R({ peak: S({ p50: 79, attempts: 1_680 }), off: S({ p50: 40, p95: 42, spread: 2, spikes: 300, answered: 8_390, attempts: 8_400 }) }), "all", C, 60)
assert.deepEqual(a.flags, ["peak", "volatile"])
// Rounds missing while online keep a clean record from reading as stable.
a = assessNet(R({ all: S({ attempts: 7_000, answered: 6_990, coverage: 69 }) }), "all", C, 60)
assert.deepEqual(a.flags, ["limited"])
assert.ok(a.reasons.some((x) => x.includes("不能判定为稳定")))
// Offline time alone (rounds present whenever online) is disclosed but not "missing".
a = assessNet(R({ all: S({ attempts: 7_000, answered: 6_990, coverage: 69, online_minutes: 7_000 }) }), "all", C, 60)
assert.ok(a.flags.includes("stable") && a.reasons.some((x) => x.includes("在线约 69%")))
// Unknown history: a decline says the periods may not be comparable.
a = assessNet(R({ recent: S({ p50: 80 }), previous: S({ p50: 40 }), series_since: null }), "all", C, 60)
assert.ok(a.reasons.some((x) => x.includes("不一定完全可比")))

// ---- shared observation and helpers ----
// Shared: the flagged nodes' degraded dates must coincide.
const node = (i: number, days: string[]) => ({ node: { id: i, name: `n${i}` }, a: { flags: ["peak" as const], reasons: [], sufficient: true }, r: { peak_days: days, decline_days: [] } })
let sh = shared([node(1, ["d1", "d2"]), node(2, ["d1", "d2", "d3"]), node(3, ["d2", "d1"]), node(4, [])], C, 7)
assert.deepEqual([sh.peak.nodes, sh.peak.dates], [["n1", "n2", "n3"], ["d1", "d2"]])
sh = shared([node(1, ["d1"]), node(2, ["d2"]), node(3, ["d3"])], C, 7)
assert.deepEqual(sh.peak.nodes, [], "three nodes flagged on different days: no shared observation")
sh = shared([node(1, ["d1"]), node(2, ["d1"]), node(3, ["d1"])], C, 7)
assert.deepEqual(sh.peak.nodes, [], "one common day in a week is not enough")
assert.deepEqual(shared([node(1, ["d1"]), node(2, ["d1"]), node(3, ["d1"])], C, 1).peak.dates, ["d1"], "a 24-hour range has one day")
assert.deepEqual(worse(60, 40, C), { ms: 20, pct: 50 })
assert.equal(worse(60, null, C), null)
assert.deepEqual(delta(S({ p50: 50, p95: 70, fail_rate: 1 }), S({ p50: 40, p95: 60, fail_rate: 0.5 })), { p50: 10, p95: 10, fail: 0.5 })
assert.equal(peakLabel({ peak_start: 22, peak_end: 2 }), "22:00–02:00")
assert.equal(peakLabel({ peak_start: 20, peak_end: 24 }), "20:00–00:00")

console.log("network tests passed")
