/// <reference types="node" />
// Enhanced fork: expiry semantics shared by the node filters and the dashboard.
import assert from "node:assert/strict"
import { byUrgency, dueText, expiryWindow, isExpired, isExpiring, needsRenewal, nextExpiry, staleReason, urgency } from "./renewal.ts"

// The window follows notify_expiry; unset or 0 keeps upstream's 7.
assert.equal(expiryWindow("30"), 30)
assert.equal(expiryWindow("7"), 7)
assert.equal(expiryWindow("0"), 7)
assert.equal(expiryWindow(undefined), 7)

// Expired and expiring never overlap, and together they are what needs renewing.
const at = (expires_in: number | null) => ({ expires_in })
for (const [days, expired, expiring] of [[-30, true, false], [-1, true, false], [0, false, true], [7, false, true], [8, false, false], [null, false, false]] as const) {
  assert.equal(isExpired(at(days)), expired, `expired at ${days}`)
  assert.equal(isExpiring(at(days), 7), expiring, `expiring at ${days}`)
  assert.equal(needsRenewal(at(days), 7), expired || expiring, `renewal at ${days}`)
}
assert.equal(isExpiring(at(30), 30), true, "a 30-day window includes day 30")

// One more cycle, by the node form's calculation, end-of-month clamped.
assert.equal(nextExpiry({ billing_cycle: "monthly", expires_at: "2026-01-31" }), "2026-02-28")
assert.equal(nextExpiry({ billing_cycle: "yearly", expires_at: "2026-12-02" }), "2027-12-02")
assert.equal(nextExpiry({ billing_cycle: "5m", expires_at: "2026-10-15" }), "2027-03-15")
assert.equal(nextExpiry({ billing_cycle: "once", expires_at: "2026-12-02" }), null, "a one-off plan has no next cycle")
assert.equal(nextExpiry({ billing_cycle: "monthly", expires_at: null }), null)
assert.equal(nextExpiry({ billing_cycle: "fortnightly", expires_at: "2026-12-02" }), null, "an unknown cycle is not guessed")
// A long-overdue node moves one paid cycle, not to the future: past payments are not invented.
assert.equal(nextExpiry({ billing_cycle: "monthly", expires_at: "2026-06-10" }), "2026-07-10")

// Most overdue first, then the soonest due; names break ties.
const list = [
  { id: 1, name: "b", expires_in: 5 },
  { id: 2, name: "a", expires_in: -3 },
  { id: 3, name: "c", expires_in: 0 },
  { id: 4, name: "a", expires_in: 5 },
  { id: 5, name: "z", expires_in: null },
]
assert.deepEqual(byUrgency(list).map((n) => n.id), [2, 3, 4, 1, 5])

assert.equal(urgency(-1), "expired")
assert.equal(urgency(0), "today")
assert.equal(urgency(3), "soon")
assert.equal(urgency(4), "upcoming")
assert.equal(dueText(-2), "已过期 2 天")
assert.equal(dueText(0), "今天到期")
assert.equal(dueText(12), "还剩 12 天")

// A renewal is written only against the copy it was confirmed on.
const seen = { expires_at: "2026-12-01", billing_cycle: "monthly" }
assert.equal(staleReason(seen, { ...seen }), null)
assert.match(staleReason(seen, { ...seen, expires_at: "2027-01-01" })!, /2027-01-01/, "already renewed in another tab")
assert.match(staleReason(seen, { ...seen, billing_cycle: "yearly" })!, /付款周期/)
assert.match(staleReason(seen, undefined)!, /删除/)
assert.match(staleReason(seen, { ...seen, expires_at: null })!, /未设置/)

console.log("renewal tests passed")
