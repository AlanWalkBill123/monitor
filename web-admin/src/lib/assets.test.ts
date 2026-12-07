/// <reference types="node" />
// Enhanced fork: cost normalisation, recovery projects, conversion, totals,
// collections and the cash-flow calendar.
import assert from "node:assert/strict"
import {
  collections,
  collectionsIn,
  type Core,
  convert,
  costOf,
  economics,
  EMPTY_LISTED,
  listedWithDefaults,
  type ListedProject,
  monthEnd,
  monthTotals,
  overduePeriods,
  pendingDecision,
  type Rates,
  rateOf,
  receiptDefaults,
  recoveryLines,
  recoveryOf,
  renewalsIn,
  round2,
  stepDue,
  sumIn,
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
const asset = (a: Partial<Core> = {}): Core => ({ ...EMPTY_LISTED, ...a })
let seq = 0
const project = (amount: number, cycle = "monthly", currency = "USD", p: Partial<ListedProject> = {}): ListedProject => ({
  id: `p${++seq}`, name: "出租", counterparty: "", amount, currency, cycle, due: null, anchor: null, lead: null,
  status: "active", notes: false, last_paid: null, ...p,
})
const back = (amount: number, cycle = "monthly", currency = "USD", status: ListedProject["status"] = "active") =>
  asset({ projects: [project(amount, cycle, currency, { status })] })

// Rates as Frankfurter publishes them, per euro; USD is the base here unless said.
const quotes = {
  EUR: { rate: 1, date: "2027-03-01" },
  USD: { rate: 1.25, date: "2027-03-01" },
  CNY: { rate: 9, date: "2027-03-01" },
  HKD: { rate: 10, date: "2027-02-01" },
}
const R: Rates = { base: "USD", manual: [], quotes, provider: "Frankfurter", today: "2027-03-02" }
const CNY: Rates = { ...R, base: "CNY" }
const NONE: Rates = { ...R, quotes: {} }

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
  assert.deepEqual(costOf(node(1, price, cycle), EMPTY_LISTED), { state: "recurring", currency: "USD", monthly }, cycle)
}
// A price of 0 is unknown unless confirmed free: never silently zero.
assert.deepEqual(costOf(node(1, 0, "monthly"), EMPTY_LISTED), { state: "unknown", currency: "USD", monthly: null })
assert.deepEqual(costOf(node(1, 0, "monthly"), asset({ free: true })), { state: "free", currency: "USD", monthly: 0 })
assert.equal(costOf(node(1, 99, "once"), EMPTY_LISTED).state, "once", "one-off costs are not recurring")
assert.equal(costOf(node(1, 9, "weekly"), EMPTY_LISTED).state, "unsupported")

// ---- confirmed free vs missing billing (Phase 8 fix B) ----
// Free needs no recurring interval: a one-off or unreadable cycle with price 0 is still free.
for (const cycle of ["monthly", "once", "weekly", "yearly"]) {
  assert.deepEqual(costOf(node(1, 0, cycle), asset({ free: true })), { state: "free", currency: "USD", monthly: 0 }, cycle)
  assert.equal(costOf(node(1, 0, cycle), EMPTY_LISTED).state, "unknown", `${cycle}: an unconfirmed 0 is never free`)
}
assert.equal(costOf(node(1, 5, "monthly"), asset({ free: true })).state, "recurring", "a real price wins over a stale flag")
{
  const s0 = summarize([node(1, 0, "monthly", "JPY"), node(2, 0, "monthly"), node(3, 5, "monthly")], { 1: asset({ free: true }) }, R)
  assert.deepEqual([s0.counts.free, s0.counts.unknown], [1, 1])
  assert.equal(s0.unified.counted, 2, "the free node counts as configured, even in a currency without a rate")
  assert.equal(s0.unified.cost, 5)
  assert.deepEqual(s0.unified.missing, [], "0 needs no rate")
}

// ---- recovery projects: each active one, per month ----
assert.deepEqual(recoveryOf(back(9, "quarterly")), { monthly: 3, currency: "USD" })
assert.deepEqual(recoveryOf(back(18, "semiannual")), { monthly: 3, currency: "USD" })
assert.deepEqual(recoveryOf(back(36, "yearly")), { monthly: 3, currency: "USD" })
assert.deepEqual(recoveryOf(back(4, "2m")), { monthly: 2, currency: "USD" }, "a custom interval")
assert.equal(recoveryOf(back(3, "monthly", "USD", "paused")), null, "paused expects nothing")
assert.equal(recoveryOf(back(3, "monthly", "USD", "ended")), null, "ended expects nothing")
assert.equal(recoveryOf(EMPTY_LISTED), null)
const several = asset({ projects: [project(3), project(9, "quarterly"), project(5, "monthly", "USD", { status: "paused" })] })
assert.deepEqual(recoveryOf(several), { monthly: 6, currency: "USD" }, "every active project, summed")
const twoCurrencies = asset({ projects: [project(3), project(20, "monthly", "CNY")] })
assert.equal(recoveryOf(twoCurrencies), null, "no single-currency figure")
assert.deepEqual(recoveryLines(twoCurrencies).map((l) => [l.monthly, l.currency]), [[3, "USD"], [20, "CNY"]])

// ---- exchange rates: same, manual either way, crossed through the euro, missing ----
assert.deepEqual(rateOf(R, "USD"), { rate: 1, date: null, source: "same", stale: false })
assert.equal(rateOf(R, "CNY")!.rate, 1.25 / 9)
assert.equal(rateOf(CNY, "USD")!.rate, 9 / 1.25)
assert.equal(rateOf(R, "CNY")!.date, "2027-03-01")
assert.equal(rateOf(R, "HKD")!.date, "2027-02-01", "a pair is as old as its older rate")
assert.equal(rateOf(R, "HKD")!.stale, true, "older than seven days")
assert.equal(rateOf(R, "CNY")!.stale, false)
assert.equal(rateOf(R, "JPY"), null, "never 1:1")
assert.equal(convert(R, 100, "JPY"), null)
assert.equal(convert(NONE, 5, "USD"), 5, "the base itself needs no rate")
const manual: Rates = { ...R, manual: [{ from: "CNY", to: "USD", rate: 0.14, date: "2026-12-01" }, { from: "USD", to: "JPY", rate: 150, date: "2026-12-01" }] }
assert.deepEqual(rateOf(manual, "CNY"), { rate: 0.14, date: "2026-12-01", source: "manual", stale: false }, "manual wins")
assert.equal(round2(convert(manual, 300, "JPY")!), 2, "inverse of a manual rate")

// ---- the worked examples, now with conversion ----
// $60 a year is $5 a month; $3 back leaves $2.
let e = economics(node(1, 60, "yearly"), back(3), R)
assert.deepEqual([e.status, e.net, round2(e.ratio!)], ["partial", 2, 0.6])
// $5 a month earning $6 back is a net gain of $1.
e = economics(node(1, 5, "monthly"), back(6), R)
assert.deepEqual([e.status, e.net, e.ratio], ["full", -1, 1.2])
assert.equal(economics(node(1, 5, "monthly"), back(5), R).status, "full", "exactly covered")
e = economics(node(1, 5, "monthly"), EMPTY_LISTED, R)
assert.deepEqual([e.status, e.net], ["none", 5])
// Free with recovery: all gain, no ratio to divide by.
e = economics(node(1, 0, "monthly"), { ...back(2), free: true }, R)
assert.deepEqual([e.status, e.net, e.ratio], ["full", -2, null])
// Different currencies now convert: $10 cost, ¥45 back at 7.2 ¥/$ is $6.25.
e = economics(node(1, 10, "monthly", "USD"), back(45, "monthly", "CNY"), R)
assert.deepEqual([e.status, round2(e.recoveryBase!), round2(e.net!), e.ratio], ["partial", 6.25, 3.75, 0.625])
// The same in a CNY base: ¥90 cost, ¥45 back.
e = economics(node(1, 10, "monthly", "USD"), back(45, "monthly", "CNY"), CNY)
assert.deepEqual([round2(e.costBase!), round2(e.net!), round2(e.ratio!)], [72, 27, 0.63])
// Without a rate: no net and no ratio, the currency named.
e = economics(node(1, 10, "monthly", "USD"), back(45, "monthly", "JPY"), R)
assert.deepEqual([e.status, e.net, e.ratio, e.missing], ["norate", null, null, ["JPY"]])
// One currency on both sides needs no rate for its ratio, even when the base cannot be reached.
e = economics(node(1, 10, "monthly", "JPY"), back(5, "monthly", "JPY"), R)
assert.deepEqual([e.status, e.ratio, e.net, e.missing], ["partial", 0.5, null, ["JPY"]])
// Recovery beside an unknown or one-off cost is not profit.
assert.equal(economics(node(1, 0, "monthly"), back(3), R).status, "nocost")
assert.equal(economics(node(1, 50, "once"), back(3), R).status, "nocost")

// ---- rounding: half-up at cents, sums before rounding ----
assert.equal(round2(100 / 12), 8.33)
assert.equal(round2(1.005), 1.01, "binary 1.00499… still rounds up")
assert.equal(round2(-1.005), -1.01)
assert.equal(round2(0.1 + 0.2), 0.3)
let s = summarize([node(1, 10, "yearly"), node(2, 10, "yearly"), node(3, 10, "yearly")], {}, R)
assert.equal(round2(s.unified.cost), 2.5, "summed unrounded, not 3 × 0.83")
assert.equal(round2(s.unified.cost * 12), 30, "annualised from the unrounded monthly")

// ---- totals: unified in the base, per currency beside them ----
const nodes = [
  node(1, 60, "yearly", "USD"), // $5, $3 back: partial
  node(2, 5, "monthly", "USD"), // $5, $6 back: full
  node(3, 90, "monthly", "CNY"), // ¥90 = $12.5, nothing back
  node(4, 10, "monthly", "USD"), // $10, ¥36 back = $5
  node(5, 0, "monthly", "HKD"), // unknown cost, HK$10 back: excluded from sums
  node(6, 0, "monthly", "USD"), // confirmed free
  node(7, 100, "once", "USD"), // one-off: excluded
  node(8, 1000, "monthly", "JPY"), // no rate: kept out and named
  node(9, 20, "monthly", "USD"), // $20, ¥100 + JP¥500 back: the yen line is kept out
]
const assets: Record<number, Core> = {
  1: { ...back(3), intent: "drop", purposes: ["出租"] },
  2: { ...back(6), intent: "drop", important: true, purposes: ["共享转发", "落地机"] },
  3: asset({ purposes: [UNUSED], intent: "keep" }),
  4: back(36, "monthly", "CNY"),
  5: back(10, "monthly", "HKD"),
  6: asset({ free: true, intent: "watch" }),
  9: asset({ projects: [project(90, "monthly", "CNY"), project(500, "monthly", "JPY"), project(1, "monthly", "USD", { due: null })] }),
}
s = summarize(nodes, assets, R)
const u = s.unified
assert.equal(u.base, "USD")
assert.deepEqual([round2(u.cost), round2(u.recovery), round2(u.net)], [52.5, 27.5, 25])
assert.equal(u.counted, 6, "1, 2, 3, 4, 6, 9")
assert.deepEqual(u.missing, [{ currency: "JPY", nodes: 2 }], "the yen cost and the yen recovery, never as 1:1")
assert.deepEqual(u.used.map((x) => x.currency), ["CNY"])
assert.equal(round2(u.coverage!), round2(27.5 / 52.5))
// Savings: node 1 saves $2, node 2 loses its $1 gain.
assert.deepEqual([u.savings, u.dropping], [1, 2])
const usd = s.totals.find((t) => t.currency === "USD")!
assert.deepEqual([usd.cost, usd.recovery], [40, 10], "per currency, unconverted: $3 + $6 + $1")
assert.equal(s.totals.find((t) => t.currency === "HKD"), undefined, "unknown cost: neither side summed")
assert.equal(s.counts.norate, 1, "node 9; node 8 expects nothing back")
assert.equal(s.counts.unset, 7, "every active project here lacks a due date: 需配置")
// The same fleet in a CNY base totals the same money.
const inCny = summarize(nodes, assets, CNY).unified
assert.equal(round2(inCny.cost), round2(52.5 * 7.2))
// Switching every rate off leaves only the base currency's nodes, flagged.
const bare = summarize(nodes, assets, NONE).unified
assert.equal(round2(bare.cost), 40)
assert.deepEqual(bare.missing.map((m) => m.currency), ["CNY", "JPY"])

// ---- existing nodes default to unclassified, not unused ----
const fresh = withDefaults(undefined)
assert.deepEqual([fresh.purposes, fresh.intent, fresh.important], [[], "undecided", false])
assert.equal("recovery" in fresh, false, "the main record no longer holds recovery")
assert.deepEqual(withDefaults({ intent: "keep" }).services, [], "a partial record gains the missing fields")
const listed = listedWithDefaults({ services: 3, notes: true }, { version: 4, projects: [project(9, "quarterly")] })
assert.deepEqual([listed.purposes, listed.services, listed.version, listed.projects.length], [[], 3, 4, 1])
assert.deepEqual(listedWithDefaults(undefined).projects, [], "no book: no projects")

// ---- decisions pending before expiry ----
assert.equal(pendingDecision({ expires_in: 3 }, asset(), 7), true, "undecided and due")
assert.equal(pendingDecision({ expires_in: -2 }, asset({ intent: "watch" }), 7), true, "watching and overdue")
assert.equal(pendingDecision({ expires_in: 3 }, asset({ intent: "keep" }), 7), false, "decided")
assert.equal(pendingDecision({ expires_in: 30 }, asset(), 7), false, "not yet due")

// ---- collection due dates: back to the agreed day, leap years ----
// The same cases as the hub's recovery::tests::steps_keep_the_month_end_and_leap_days.
let d = "2027-01-31"
const seen: string[] = []
for (let i = 0; i < 4; i++) seen.push((d = stepDue(d, 1, 31)))
assert.deepEqual(seen, ["2027-02-28", "2027-03-31", "2027-04-30", "2027-05-31"])
assert.equal(stepDue("2028-01-31", 1, 31), "2028-02-29")
assert.equal(stepDue("2028-02-29", 12, 29), "2029-02-28")
assert.equal(stepDue("2031-02-28", 12, 29), "2032-02-29")
assert.equal(stepDue("2027-11-30", 3, 30), "2028-02-29")
assert.equal(stepDue("2027-12-15", 1, 15), "2028-01-15")
assert.equal(stepDue("2027-12-15", 1, null), "2028-01-15", "no anchor: the date's own day")

// ---- outstanding, reminders and the 已收款 proposal ----
assert.equal(overduePeriods({ due: "2027-01-31", cycle: "monthly", anchor: 31 }, "2027-04-01"), 3, "Jan, Feb and Mar unpaid")
assert.equal(overduePeriods({ due: "2027-03-02", cycle: "monthly", anchor: 2 }, "2027-03-02"), 0, "due today is not overdue")
assert.equal(overduePeriods({ due: null, cycle: "monthly", anchor: null }, "2027-03-02"), 0)
const ns = [{ id: 1, name: "hk" }, { id: 2, name: "sg" }]
const book = {
  1: { projects: [
    project(10, "monthly", "USD", { due: "2027-03-05", anchor: 5 }), // 3 days: listed
    project(10, "monthly", "USD", { due: "2027-03-20", anchor: 20 }), // 18 days: not yet
    project(10, "monthly", "USD", { due: "2027-03-20", anchor: 20, lead: 30 }), // its own lead: listed
    project(10, "monthly", "USD", { due: "2027-02-01", anchor: 1, status: "paused" }), // paused: not listed
    project(10, "monthly", "USD", { due: null }), // 需配置: not listed
  ] },
  2: { projects: [project(10, "monthly", "USD", { due: "2027-01-15", anchor: 15 })] }, // overdue twice
}
const coll = collections(ns, book, "2027-03-02", 7)
assert.deepEqual(coll.map((c) => [c.node.name, c.due, c.left, c.periods]), [
  ["sg", "2027-01-15", -46, 2],
  ["hk", "2027-03-05", 3, 0],
  ["hk", "2027-03-20", 18, 0],
])
assert.deepEqual(receiptDefaults({ due: "2027-01-31", cycle: "quarterly", anchor: 31, amount: 30, currency: "CNY" }, "2027-02-02"), {
  amount: 30, currency: "CNY", paid_on: "2027-02-02", period_from: "2027-01-31", period_to: "2027-04-30", next_due: "2027-04-30",
})

// ---- cash-flow calendar: expected collections, overdue ones kept ----
const cal = { 1: { projects: [project(10, "monthly", "USD", { due: "2027-01-31", anchor: 31 })] } }
assert.deepEqual(collectionsIn(ns, cal, 2027, 1, "2027-03-02").map((x) => [x.date, x.projected, x.overdue]), [["2027-01-31", false, true]])
assert.deepEqual(collectionsIn(ns, cal, 2027, 2, "2027-03-02").map((x) => [x.date, x.projected, x.overdue]), [["2027-02-28", true, true]], "a later unpaid period is overdue too")
assert.deepEqual(collectionsIn(ns, cal, 2027, 3, "2027-03-02").map((x) => [x.date, x.overdue]), [["2027-03-31", false]], "back to the 31st")
assert.equal(collectionsIn(ns, cal, 2026, 12, "2027-03-02").length, 0, "nothing before the stored due date")
// Sums in the base: a missing rate is named, an unknown amount counted.
const sum = sumIn(R, [{ amount: 10, currency: "USD" }, { amount: 72, currency: "CNY" }, { amount: 5, currency: "JPY" }, { amount: null, currency: "USD" }])
assert.deepEqual([round2(sum.total), sum.missing, sum.unknown, sum.count], [20, ["JPY"], 1, 2])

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
