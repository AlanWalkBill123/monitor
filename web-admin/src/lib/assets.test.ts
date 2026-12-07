/// <reference types="node" />
// Enhanced fork: cost normalisation, recovery, totals and the renewal calendar.
import assert from "node:assert/strict"
import {
  type Asset,
  costOf,
  economics,
  EMPTY_ASSET,
  listedWithDefaults,
  monthEnd,
  monthTotals,
  pendingDecision,
  recoveryOf,
  renewalsIn,
  round2,
  summarize,
  UNUSED,
  withDefaults,
} from "./assets.ts"
import { nextExpiry } from "./renewal.ts"

const node = (id: number, price: number, billing_cycle: string, currency = "USD", expires_at: string | null = null) => ({
  id,
  name: `n${id}`,
  price,
  currency,
  billing_cycle,
  expires_at,
})
const asset = (a: Partial<Asset> = {}): Asset => ({ ...EMPTY_ASSET, ...a })
const back = (amount: number, cycle = "monthly", currency = "USD", enabled = true) =>
  asset({ recovery: { enabled, amount, currency, cycle, note: "" } })

// ---- cost normalisation: monthly, quarterly, semiannual, annual, and the rest ----
for (const [cycle, price, monthly] of [
  ["monthly", 5, 5],
  ["quarterly", 15, 5],
  ["semiannual", 30, 5],
  ["yearly", 60, 5],
  ["biennial", 120, 5],
  ["triennial", 180, 5],
  ["18m", 90, 5],
] as const) {
  assert.deepEqual(costOf(node(1, price, cycle), EMPTY_ASSET), { state: "recurring", currency: "USD", monthly }, cycle)
}
// A price of 0 is unknown unless confirmed free: never silently zero.
assert.deepEqual(costOf(node(1, 0, "monthly"), EMPTY_ASSET), { state: "unknown", currency: "USD", monthly: null })
assert.deepEqual(costOf(node(1, 0, "monthly"), asset({ free: true })), { state: "free", currency: "USD", monthly: 0 })
assert.equal(costOf(node(1, 99, "once"), EMPTY_ASSET).state, "once", "one-off costs are not recurring")
assert.equal(costOf(node(1, 99, "once"), EMPTY_ASSET).monthly, null)
assert.equal(costOf(node(1, 9, "weekly"), EMPTY_ASSET).state, "unsupported")

// ---- recovery normalisation ----
assert.deepEqual(recoveryOf(back(3)), { monthly: 3, currency: "USD" })
assert.deepEqual(recoveryOf(back(9, "quarterly")), { monthly: 3, currency: "USD" })
assert.deepEqual(recoveryOf(back(18, "semiannual")), { monthly: 3, currency: "USD" })
assert.deepEqual(recoveryOf(back(36, "yearly")), { monthly: 3, currency: "USD" })
assert.equal(recoveryOf(back(3, "monthly", "USD", false)), null, "switched off")
assert.equal(recoveryOf(EMPTY_ASSET), null)

// ---- the three worked examples ----
// $60 a year is $5 a month; $3 back leaves $2.
let e = economics(node(1, 60, "yearly"), back(3))
assert.deepEqual([e.status, e.net, round2(e.ratio!)], ["partial", 2, 0.6])
// $5 a month earning $6 back is a net gain of $1.
e = economics(node(1, 5, "monthly"), back(6))
assert.deepEqual([e.status, e.net, e.ratio], ["full", -1, 1.2])
// Exactly covered is full.
assert.equal(economics(node(1, 5, "monthly"), back(5)).status, "full")
// No recovery: the whole cost is net.
assert.deepEqual([economics(node(1, 5, "monthly"), EMPTY_ASSET).status, economics(node(1, 5, "monthly"), EMPTY_ASSET).net], ["none", 5])
// Free with recovery: all gain, no ratio to divide by.
e = economics(node(1, 0, "monthly"), { ...back(2), free: true })
assert.deepEqual([e.status, e.net, e.ratio], ["full", -2, null])
// Different currencies: no net and no ratio without an exchange rate.
e = economics(node(1, 5, "monthly", "USD"), back(30, "monthly", "CNY"))
assert.deepEqual([e.status, e.net, e.ratio], ["mixed", null, null])
// Recovery beside an unknown or one-off cost is not profit.
assert.equal(economics(node(1, 0, "monthly"), back(3)).status, "nocost")
assert.equal(economics(node(1, 50, "once"), back(3)).status, "nocost")

// ---- rounding: half-up at cents, sums before rounding ----
assert.equal(round2(100 / 12), 8.33)
assert.equal(round2(1.005), 1.01, "binary 1.00499… still rounds up")
assert.equal(round2(-1.005), -1.01)
assert.equal(round2(0.1 + 0.2), 0.3)
// Three nodes at $10/yr: summed unrounded (2.50) rather than 3 × 0.83 (2.49).
let s = summarize([node(1, 10, "yearly"), node(2, 10, "yearly"), node(3, 10, "yearly")], {})
assert.equal(round2(s.totals[0].cost), 2.5)
assert.equal(round2(s.totals[0].cost * 12), 30, "annualised from the unrounded monthly")

// ---- totals per currency, never converted ----
const nodes = [
  node(1, 60, "yearly", "USD"), // $5, $3 back: partial
  node(2, 5, "monthly", "USD"), // $5, $6 back: full
  node(3, 30, "monthly", "CNY"), // ¥30, nothing back
  node(4, 10, "monthly", "USD"), // $10, ¥20 back: mixed
  node(5, 0, "monthly", "HKD"), // unknown cost, HK$10 back: excluded from sums
  node(6, 0, "monthly", "USD"), // confirmed free
  node(7, 100, "once", "USD"), // one-off: excluded
]
const assets: Record<number, Asset> = {
  1: { ...back(3), intent: "drop", purposes: ["出租"] },
  2: { ...back(6), intent: "drop", important: true, purposes: ["共享转发", "落地机"] },
  3: asset({ purposes: [UNUSED], intent: "keep" }),
  4: back(20, "monthly", "CNY"),
  5: back(10, "monthly", "HKD"),
  6: asset({ free: true, intent: "watch" }),
}
s = summarize(nodes, assets)
const usd = s.totals.find((t) => t.currency === "USD")!
const cny = s.totals.find((t) => t.currency === "CNY")!
assert.equal(s.totals.find((t) => t.currency === "HKD"), undefined, "unknown cost: neither side summed")
assert.deepEqual([usd.cost, usd.recovery, usd.net], [20, 9, 11])
assert.equal(round2(usd.coverage!), 0.45)
assert.deepEqual([cny.cost, cny.recovery, cny.net], [30, 20, 10], "the mixed node's recovery lands in its own currency")
// Savings: node 1 saves $2, node 2 loses its $1 gain; net $1 from two nodes.
assert.deepEqual([usd.savings, usd.dropping], [1, 2])
assert.deepEqual(
  [s.counts.full, s.counts.partial, s.counts.none, s.counts.mixed, s.counts.nocost],
  [1, 1, 3, 1, 1],
)
assert.deepEqual([s.counts.unused, s.counts.unclassified, s.counts.important, s.counts.drop], [1, 4, 1, 2])
assert.deepEqual([s.counts.unknown, s.counts.free, s.counts.once, s.counts.recurring], [1, 1, 1, 4])
assert.equal(s.counts.undecided, 4, "nodes 4 and 5 left it undecided, 7 has no record, 6 is watching")

// ---- existing nodes default to unclassified, not unused ----
const fresh = withDefaults(undefined)
assert.deepEqual([fresh.purposes, fresh.intent, fresh.important, fresh.recovery], [[], "undecided", false, null])
assert.deepEqual(withDefaults({ intent: "keep" }).services, [], "a partial record gains the missing fields")
s = summarize([node(1, 5, "monthly"), node(2, 5, "monthly")], {})
assert.deepEqual([s.counts.unclassified, s.counts.unused], [2, 0])

// ---- the listed form computes exactly what the full record does ----
const listed = listedWithDefaults({ recovery: { enabled: true, amount: 9, currency: "USD", cycle: "quarterly", note: "" }, services: 3, notes: true })
assert.deepEqual([listed.purposes, listed.intent, listed.services, listed.notes], [[], "undecided", 3, true])
assert.deepEqual(economics(node(1, 60, "yearly"), listed), economics(node(1, 60, "yearly"), back(9, "quarterly")))
assert.deepEqual(listedWithDefaults(undefined).services, 0)

// ---- decisions pending before expiry ----
assert.equal(pendingDecision({ expires_in: 3 }, asset(), 7), true, "undecided and due")
assert.equal(pendingDecision({ expires_in: -2 }, asset({ intent: "watch" }), 7), true, "watching and overdue")
assert.equal(pendingDecision({ expires_in: 3 }, asset({ intent: "keep" }), 7), false, "decided")
assert.equal(pendingDecision({ expires_in: 3 }, asset({ intent: "drop" }), 7), false, "decided")
assert.equal(pendingDecision({ expires_in: 30 }, asset(), 7), false, "not yet due")
assert.equal(pendingDecision({ expires_in: null }, asset(), 7), false, "no date")

// ---- renewal calendar ----
assert.equal(monthEnd(2028, 2), "2028-02-29", "leap year")
assert.equal(monthEnd(2027, 2), "2027-02-28")
assert.equal(monthEnd(2026, 12), "2026-12-31", "year boundary")

// The stored date is real; later ones are projected one cycle at a time,
// clamping at month ends the way the renew button does.
const monthly31 = [node(1, 5, "monthly", "USD", "2028-01-31")]
assert.deepEqual(renewalsIn(monthly31, {}, 2028, 1).map((d) => [d.date, d.projected]), [["2028-01-31", false]])
assert.deepEqual(renewalsIn(monthly31, {}, 2028, 2).map((d) => [d.date, d.projected]), [["2028-02-29", true]])
assert.deepEqual(renewalsIn(monthly31, {}, 2028, 3).map((d) => d.date), ["2028-03-29"], "clamped once, as successive renewals are")
assert.equal(renewalsIn(monthly31, {}, 2027, 12).length, 0, "nothing before the stored date")
// The first projection equals what one renewal would set.
assert.equal(renewalsIn(monthly31, {}, 2028, 2)[0].date, nextExpiry({ expires_at: "2028-01-31", billing_cycle: "monthly" }))
// Yearly across a leap day.
const leap = [node(2, 60, "yearly", "USD", "2028-02-29")]
assert.deepEqual(renewalsIn(leap, {}, 2029, 2).map((d) => d.date), ["2029-02-28"])
// Quarterly across the year boundary.
const quarterly = [node(3, 15, "quarterly", "CNY", "2026-11-15")]
assert.deepEqual(renewalsIn(quarterly, {}, 2027, 2).map((d) => [d.date, d.amount, d.currency]), [["2027-02-15", 15, "CNY"]])
assert.equal(renewalsIn(quarterly, {}, 2027, 1).length, 0)
// Several nodes on one day, ordered by name.
const sameDay = [node(5, 5, "monthly", "USD", "2027-03-10"), node(4, 7, "monthly", "USD", "2027-03-10")]
assert.deepEqual(renewalsIn(sameDay, {}, 2027, 3).map((d) => d.node.name), ["n4", "n5"])
// 到期不续: the stored date only, flagged, never projected.
const dropping = renewalsIn(monthly31, { 1: asset({ intent: "drop" }) }, 2028, 1)
assert.deepEqual([dropping.length, dropping[0].drop], [1, true])
assert.equal(renewalsIn(monthly31, { 1: asset({ intent: "drop" }) }, 2028, 2).length, 0)
// One-off plans end once; no date, no entry.
assert.deepEqual(renewalsIn([node(6, 99, "once", "USD", "2027-05-01")], {}, 2027, 5).map((d) => [d.once, d.amount]), [[true, null]])
assert.equal(renewalsIn([node(6, 99, "once", "USD", "2027-05-01")], {}, 2027, 6).length, 0)
assert.equal(renewalsIn([node(7, 5, "monthly")], {}, 2027, 5).length, 0)

// Month totals by currency, leaving out 不续, one-off ends and unknown prices.
const due = renewalsIn(
  [
    node(1, 5, "monthly", "USD", "2027-04-02"),
    node(2, 60, "yearly", "USD", "2027-04-09"),
    node(3, 30, "monthly", "CNY", "2027-04-09"),
    node(4, 9, "monthly", "USD", "2027-04-20"),
    node(5, 0, "monthly", "USD", "2027-04-21"),
    node(6, 0, "monthly", "USD", "2027-04-22"),
  ],
  { 4: asset({ intent: "drop" }), 6: asset({ free: true }) },
  2027,
  4,
)
const totals = monthTotals(due)
assert.deepEqual(totals.sums, [{ currency: "USD", amount: 65, count: 3 }, { currency: "CNY", amount: 30, count: 1 }])
assert.deepEqual([totals.unknown, totals.dropping], [1, 1])

console.log("assets tests passed")
