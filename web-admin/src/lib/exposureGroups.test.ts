/// <reference types="node" />
// Enhanced fork (exposure UX v2): grouping, sections and the overview's order.
import assert from "node:assert/strict"

import type { BaselineRow, EndpointRow, Hint } from "./exposure.ts"
import {
  attentionOf, baselineSection, DEFAULT_VIEW, familyLabel, folded, groupBy, missingOf, missingRequired, NO_FILTER, observed, passes,
  preview, priority, sectionOf, suggestedNotes,
} from "./exposureGroups.ts"

const hint = (name: string, group = "web", certainty: Hint["certainty"] = "suggested"): Hint => ({ name, group, certainty, basis: "port" })
const fam = (a: string) => (a.includes(":") ? "ipv6" : "ipv4")
const ep = (proto: string, addr: string, port: number, over: Partial<EndpointRow> = {}): EndpointRow => ({
  key: `${proto}|${addr}|${port}`, proto, addr, port, sockets: 1, eph: false,
  class: addr === "0.0.0.0" || addr === "::" ? "wildcard" : addr.startsWith("127.") || addr === "::1" ? "loopback" : addr.startsWith("fe80") ? "link_local" : addr.startsWith("10.") ? "private" : addr.startsWith("100.") ? "overlay" : "public",
  expected: true, required: false, confirmed: true, streak: 0, need: 2, family: fam(addr), service: null, ...over,
})
const base = (proto: string, addr: string, port: number, over: Partial<BaselineRow> = {}): BaselineRow => ({
  key: `${proto}|${addr}|${port}`, proto, addr, port, class: addr === "0.0.0.0" || addr === "::" ? "wildcard" : "public", note: "", required: false,
  since: 0, by: "admin", present: true, confirmed: true, missing: 0, family: fam(addr), service: null, ...over,
})
const P = DEFAULT_VIEW

// IPv4-only, IPv6-only and both
assert.equal(familyLabel([ep("t", "0.0.0.0", 28082)]), "IPv4")
assert.equal(familyLabel([ep("t", "::", 22)]), "IPv6")
assert.equal(familyLabel([ep("t", "0.0.0.0", 443), ep("t", "::", 443)]), "IPv4 + IPv6")
assert.equal(familyLabel([ep("t", "::ffff:10.0.0.1", 80)]), "IPv6", "a mapped address is an IPv6 socket")

// compatible observations merge; incompatible scopes never do
{
  const https = hint("HTTPS")
  const g = groupBy([ep("t", "0.0.0.0", 443, { service: https }), ep("t", "::", 443, { service: https }), ep("u", "0.0.0.0", 443)], P)
  assert.equal(g.length, 2, "TCP and UDP 443 are different endpoints")
  assert.equal(g[0].family, "IPv4 + IPv6")
  assert.equal(g[0].members.length, 2, "expansion shows every original endpoint")
  const dns = groupBy([ep("u", "127.0.0.1", 53), ep("u", "::", 53)], P)
  assert.equal(dns.length, 2, "loopback and wildcard are not equivalent bindings")
  const scopes = groupBy([ep("t", "10.0.0.5", 80), ep("t", "100.64.0.5", 80), ep("t", "fe80::1", 80), ep("t", "203.0.113.5", 80)], P)
  assert.equal(scopes.length, 4, "private, overlay, link-local and public stay apart")
  const services = groupBy([ep("u", "0.0.0.0", 53, { service: hint("DNS", "service") }), ep("u", "100.64.0.5", 53, { service: hint("组网 DNS", "overlay", "candidate") })], P)
  assert.equal(services.length, 2)
  const off = groupBy([ep("t", "0.0.0.0", 443), ep("t", "::", 443)], { ...P, merge_families: false })
  assert.equal(off.length, 2, "merging can be switched off")
}

// IPv4 expected, IPv6 unexpected: the group shows the anomaly, each member keeps its status
for (const [v4, v6] of [[true, false], [false, true]]) {
  const rows = [ep("t", "0.0.0.0", 443, { expected: v4 }), ep("t", "::", 443, { expected: v6 })]
  const by = observed(rows, P)
  const g = by.get("attention")!
  assert.equal(g.length, 1, "the group is listed under 需要关注")
  assert.equal(g[0].anomalies, 1)
  const odd = g[0].members.find((m) => !m.expected)!
  assert.equal(odd.family, v4 ? "ipv6" : "ipv4")
  assert.equal(g[0].members.find((m) => m.expected)!.expected, true)
  assert.equal([...by.values()].flat().length, 1, "never listed twice")
}

// grouped endpoints with different required statuses keep them
{
  const g = groupBy([base("t", "0.0.0.0", 22, { required: true }), base("t", "::", 22)], P)
  assert.equal(g.length, 1)
  assert.deepEqual(g[0].members.map((m) => m.required), [true, false])
}

// sections: every endpoint in exactly one; loopback and system services folded
{
  const rows = [
    ep("t", "0.0.0.0", 28082, { expected: false }),
    ep("t", "0.0.0.0", 9000, { confirmed: false, expected: false }),
    ep("u", "0.0.0.0", 40000, { confirmed: false, expected: false, eph: true }),
    ep("t", "0.0.0.0", 22, { service: hint("SSH", "sensitive") }),
    ep("u", "0.0.0.0", 68, { service: hint("DHCP 客户端", "os") }),
    ep("u", "127.0.0.53", 53, { service: hint("本地 DNS 存根", "os") }),
    ep("u", "127.0.0.1", 323, { service: hint("Chrony 本机控制", "os") }),
    ep("u", "fe80::1", 546, { service: hint("DHCPv6 客户端", "os") }),
    ep("u", "100.64.0.5", 53, { service: hint("组网 DNS（如 NetBird）", "overlay", "candidate") }),
    ep("t", "10.0.0.5", 445, { service: hint("SMB 文件共享", "sensitive") }),
    ep("t", "127.0.0.1", 6000, { expected: false }),
  ]
  const s = rows.map((r) => [r.port, sectionOf(r, P)])
  assert.deepEqual(s, [[28082, "attention"], [9000, "pending"], [40000, "pending"], [22, "business"], [68, "os"], [53, "loopback"], [323, "loopback"], [546, "link_local"], [53, "private"], [445, "business"], [6000, "loopback"]])
  assert.equal(sectionOf(rows[4], { ...P, identify_services: false }), "business", "without suggestions nothing is folded as a system service")
  assert.ok(folded("os", P) && folded("loopback", P) && folded("link_local", P))
  assert.ok(!folded("attention", P) && !folded("business", P))
  assert.ok(!folded("loopback", { ...P, hide_loopback: false }))
  const total = [...observed(rows, P).values()].flat().reduce((n, g) => n + g.members.length, 0)
  assert.equal(total, rows.length, "no endpoint is lost or duplicated")
}

// filters apply to raw endpoints
{
  const e = ep("t", "::", 22, { service: hint("SSH", "sensitive") })
  assert.ok(passes(e, NO_FILTER, P))
  assert.ok(!passes(e, { ...NO_FILTER, family: "ipv4" }, P))
  assert.ok(!passes(e, { ...NO_FILTER, ident: "unknown" }, P))
  assert.ok(passes(ep("t", "::", 28082), { ...NO_FILTER, ident: "unknown" }, P))
  assert.ok(!passes(e, { ...NO_FILTER, baseline: "unexpected" }, P))
}

// baseline: missing only from a complete collection; required prominent; absent non-required folded
{
  const req = base("t", "0.0.0.0", 443, { required: true, present: false })
  const opt = base("u", "0.0.0.0", 68, { present: false })
  assert.equal(baselineSection(req, "ok"), "missing_required")
  assert.equal(baselineSection(opt, "ok"), "absent")
  for (const s of ["partial", "offline", "stale", "failed"]) {
    assert.equal(baselineSection(req, s), "present", `unknown in ${s}, never missing`)
  }
  assert.equal(missingRequired([req, opt], "ok").length, 1)
  assert.equal(missingRequired([req, opt], "stale").length, 0)
}

// suggested notes never overwrite a note without being told to
{
  const rows = [
    base("u", "0.0.0.0", 68, { service: hint("DHCP 客户端", "os") }),
    base("t", "0.0.0.0", 22, { service: hint("SSH", "sensitive"), note: "跳板机" }),
    base("t", "0.0.0.0", 28082),
  ]
  assert.deepEqual(suggestedNotes(rows, false), { "u|0.0.0.0|68": "DHCP 客户端" })
  assert.deepEqual(suggestedNotes(rows, true), { "u|0.0.0.0|68": "DHCP 客户端", "t|0.0.0.0|22": "SSH" })
  assert.deepEqual(preview(["t|0.0.0.0|22", "t|0.0.0.0|22", "u|0.0.0.0|68"], [{ ...rows[1], required: true }, rows[0]]), { count: 2, required: 1 })
}

// the overview: anomalies first, unknown never healthy
{
  const n = (over: object) => ({ supported: true, enabled: true, state: "ok", initialized: true, reviewed: true, counts: { unexpected: 0, attention: 0, missing_required: 0 }, ...over })
  const order = [
    n({ state: "stale", counts: { unexpected: 3, attention: 3, missing_required: 2 } }),
    n({}),
    n({ reviewed: false }),
    n({ counts: { unexpected: 0, attention: 0, missing_required: 1 } }),
    n({ counts: { unexpected: 1, attention: 2, missing_required: 0 } }),
    n({ supported: false, enabled: false, state: "unsupported" }),
  ].map(priority)
  assert.deepEqual(order, [3, 4, 2, 1, 0, 9], "a stale node's old counts are not anomalies")
  assert.equal(attentionOf(n({ state: "offline", counts: { unexpected: 5, attention: 5, missing_required: 0 } })), 0)
  assert.equal(attentionOf(n({ counts: { unexpected: 1, missing_required: 0 } })), 1, "an older hub without `attention`")
  assert.equal(missingOf(n({ state: "partial", counts: { unexpected: 0, attention: 0, missing_required: 1 } })), 0)
}

console.log("exposureGroups: ok")
