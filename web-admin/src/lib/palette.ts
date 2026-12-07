// Enhanced fork: the heatmap palettes, shared by 资源分析 and 网络分析, and
// the choice kept in this browser. Six bins each, light and dark steps of
// their own. Kept apart from the component so the tests can load it.
export type PaletteKey = "classic" | "muted" | "accessible" | "blue"

export const PALETTES: { key: PaletteKey; label: string; bins: string[] }[] = [
  {
    key: "classic",
    label: "经典监控（绿→黄→橙→红）",
    bins: [
      "bg-[#1a9850] dark:bg-[#1a8a4a]",
      "bg-[#91cf60] dark:bg-[#6fb34a]",
      "bg-[#d9ef8b] dark:bg-[#c7d96f]",
      "bg-[#fee08b] dark:bg-[#f0c75e]",
      "bg-[#fc8d59] dark:bg-[#f07a45]",
      "bg-[#d73027] dark:bg-[#e04436]",
    ],
  },
  {
    key: "muted",
    label: "柔和绿→红",
    bins: [
      "bg-[#7fb08a] dark:bg-[#5f8f6a]",
      "bg-[#a9c79a] dark:bg-[#86a676]",
      "bg-[#d6d6a0] dark:bg-[#b3b27c]",
      "bg-[#e3c08f] dark:bg-[#c29f6e]",
      "bg-[#d99b80] dark:bg-[#b87a62]",
      "bg-[#c47a74] dark:bg-[#a65c57]",
    ],
  },
  {
    key: "accessible",
    label: "无障碍蓝→橙（不靠红绿区分）",
    bins: [
      "bg-[#08519c] dark:bg-[#2b6cb0]",
      "bg-[#3182bd] dark:bg-[#4a90c8]",
      "bg-[#9ecae1] dark:bg-[#8bb8d4]",
      "bg-[#fdd0a2] dark:bg-[#f2b880]",
      "bg-[#fd8d3c] dark:bg-[#f7883a]",
      "bg-[#d94801] dark:bg-[#e85d10]",
    ],
  },
  {
    key: "blue",
    label: "原蓝色渐变",
    bins: [
      "bg-[#cce3fd] dark:bg-[#0e3d7e]",
      "bg-[#9dc8f7] dark:bg-[#1757ac]",
      "bg-[#6aabf1] dark:bg-[#2370cd]",
      "bg-[#338ced] dark:bg-[#338ced]",
      "bg-[#2370cd] dark:bg-[#6aabf1]",
      "bg-[#0f4a96] dark:bg-[#b6d5f8]",
    ],
  },
]

export const STORAGE = "monitor.heatmap.palette"
export const EVENT = "monitor-heatmap-palette"

export function storedPalette(): PaletteKey {
  try {
    const v = localStorage.getItem(STORAGE)
    return PALETTES.some((p) => p.key === v) ? (v as PaletteKey) : "classic"
  } catch {
    return "classic"
  }
}

export function savePalette(p: PaletteKey) {
  try {
    localStorage.setItem(STORAGE, p)
  } catch {
    // Private mode or blocked storage: the choice lasts for this page only.
  }
}
