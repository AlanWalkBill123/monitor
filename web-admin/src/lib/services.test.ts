/// <reference types="node" />
// Enhanced fork (Phase 11): service version wording.
import assert from "node:assert/strict"
import { EMPTY_META, isEmptyMeta, metaByName, versionStatus } from "./services.ts"

const now = 1_800_000_000
const m = (o: Partial<typeof EMPTY_META>) => ({ ...EMPTY_META, ...o })

assert.equal(versionStatus(m({}), now).label, "版本未知")
assert.ok(versionStatus(m({ image: "vaultwarden/server:latest" }), now).notes[0].includes("不是版本号"))
assert.ok(versionStatus(m({ image: "vaultwarden/server" }), now).notes[0].includes("latest"), "no tag is latest")
assert.ok(versionStatus(m({ digest: "sha256:" + "a".repeat(64) }), now).notes.some((n) => n.includes("不代表应用的语义版本")))
assert.equal(versionStatus(m({ version: "1.32.0", version_source: "running_verified", verified_at: now - 86_400 }), now).label, "已核实运行版本 · 1 天前核实")
assert.equal(versionStatus(m({ version: "1.32.0", version_source: "running_verified", verified_at: now - 100 * 86_400 }), now).label, "已核实运行版本 · 待复核")
assert.equal(versionStatus(m({ version: "1.32.0", version_source: "manual" }), now).label, "手动声明 · 待复核", "no check date is stale")
assert.ok(versionStatus(m({ version: "3.0.13", version_source: "installed_package", verified_at: now }), now).notes.some((n) => n.includes("磁盘上的版本")))
assert.equal(versionStatus(m({ version: "1", version_source: "unknown" }), now).label, "版本未知")
assert.ok(isEmptyMeta(m({})))
assert.ok(!isEmptyMeta(m({ access: "public" })))
assert.deepEqual(
  Object.keys(metaByName([{ name: "Vaultwarden " }, { name: "" }, { name: "RSSHub" }], [m({ software: "Vaultwarden" }), m({ software: "x" }), m({})])),
  ["Vaultwarden"],
)
console.log("services: ok")
