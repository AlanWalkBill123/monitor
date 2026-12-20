/// <reference types="node" />
// Enhanced fork (Phase 11): 暴露面监控 wording and derivations.
import assert from "node:assert/strict"

import { address, edition, endpoint, isCustomLinux, presence, reliable, standing, stateOf, type BaselineRow, type EndpointRow } from "./exposure.ts"

const ep = (over: Partial<EndpointRow>): EndpointRow => ({
  key: "t|0.0.0.0|80", proto: "t", addr: "0.0.0.0", port: 80, sockets: 1, eph: false, class: "wildcard",
  expected: false, required: false, confirmed: true, streak: 0, need: 2, family: "ipv4", service: null, ...over,
})
const base = (over: Partial<BaselineRow>): BaselineRow => ({
  key: "t|0.0.0.0|443", proto: "t", addr: "0.0.0.0", port: 443, class: "wildcard", note: "", required: false,
  since: 0, by: "admin", present: false, confirmed: false, missing: 0, family: "ipv4", service: null, ...over,
})

// never shows an unsupported or disabled collector as a node without ports
assert.equal(stateOf("unsupported").label, "不支持")
assert.ok((stateOf("unsupported").hint).includes("不是「没有端口」"))
assert.ok((stateOf("disabled").hint).includes("无法远程开启"))
assert.ok((stateOf("offline").hint).includes("不视为端口关闭"))
for (const s of ["partial", "stale", "offline", "failed", "scope_unknown", "denied", "unsupported", "disabled", "waiting"]) {
  assert.equal(reliable(s), false)
}
assert.equal(reliable("ok"), true)

// reads a missing baseline endpoint as unknown unless the view is complete
assert.ok((presence(base({}), "partial").label).includes("未知"))
assert.ok((presence(base({}), "offline").label).includes("未知"))
assert.equal(presence(base({ missing: 1 }), "ok").label, "待确认消失（1/2）")
assert.equal(presence(base({ required: true }), "ok").label, "未监听（必需）")
assert.equal(presence(base({ present: true }), "partial").label, "在监听")

// labels endpoints by baseline and confirmation
assert.equal(standing(ep({})).label, "非基线")
assert.equal(standing(ep({ confirmed: false, streak: 1 })).label, "待确认（1/2）")
assert.equal(standing(ep({ confirmed: false, eph: true, streak: 2, need: 4, proto: "u" })).label, "临时 UDP（2/4）")
assert.equal(standing(ep({ class: "loopback" })).label, "非基线·仅本机")
assert.equal(standing(ep({ expected: true, required: true })).label, "基线·必需")

// prints IPv6 endpoints bracketed
assert.equal(address("::"), "[::]")
assert.equal(endpoint({ proto: "u", addr: "fd00::1", port: 53 }), "UDP [fd00::1]:53")
assert.equal(endpoint({ proto: "t", addr: "0.0.0.0", port: 22 }), "TCP 0.0.0.0:22")

// tells the editions apart, and keeps custom Linux nodes off the official upgrade list
assert.equal(edition({ edition: "custom-linux", os: "Debian GNU/Linux 12", agent_version: "1.3.0.1" }), "定制版 Linux")
assert.equal(edition({ edition: "", os: "Windows Server 2025", agent_version: "1.3.0.2" }), "Windows")
assert.equal(edition({ edition: "", os: "Ubuntu 24.04", agent_version: "1.3.0" }), "官方 Linux")
assert.equal(isCustomLinux({ os: "Ubuntu 24.04", agent_version: "1.3.0.1" }), true)
assert.equal(isCustomLinux({ os: "Ubuntu 24.04", agent_version: "1.3.0" }), false)
assert.equal(isCustomLinux({ os: "Windows 11", agent_version: "1.3.0.2" }), false)

console.log("exposure: ok")
