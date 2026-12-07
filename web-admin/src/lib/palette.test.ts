/// <reference types="node" />
// Enhanced fork: heatmap palettes and the remembered choice.
import assert from "node:assert/strict"
import { PALETTES, savePalette, storedPalette } from "./palette.ts"

assert.deepEqual(PALETTES.map((p) => p.key), ["classic", "muted", "accessible", "blue"])
for (const p of PALETTES) {
  assert.equal(p.bins.length, 6, p.key)
  for (const b of p.bins) assert.match(b, /^bg-\[#[0-9a-f]{6}\] dark:bg-\[#[0-9a-f]{6}\]$/, `${p.key}: light and dark steps`)
  assert.equal(new Set(p.bins).size, 6, `${p.key}: distinct bins`)
}

// No storage at all (blocked): the default, and saving does not throw.
assert.equal(storedPalette(), "classic")
savePalette("muted")

const kept = new Map<string, string>()
Object.assign(globalThis, {
  localStorage: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) },
})
assert.equal(storedPalette(), "classic", "classic is the default")
savePalette("accessible")
assert.equal(storedPalette(), "accessible", "kept across reloads")
kept.set("monitor.heatmap.palette", "rainbow")
assert.equal(storedPalette(), "classic", "an unknown value falls back")
console.log("palette tests passed")
