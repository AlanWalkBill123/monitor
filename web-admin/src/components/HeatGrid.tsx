// Enhanced fork: the weekday × hour grid shared by 资源分析 and 网络分析.
// Six bins of one of four palettes, each with its own light and dark steps;
// the choice is kept in this browser and shared by both pages. An empty cell
// is dashed, never a colour that reads as zero; a cell with thin evidence
// carries a dotted outline. Neither depends on colour alone.
import { Fragment, useEffect, useState } from "react"

import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

import { EVENT, PALETTES, savePalette, storedPalette as stored, type PaletteKey } from "@/lib/palette"

export { PALETTES, type PaletteKey }

/** The palette chosen in this browser, shared by every heatmap on every page. */
export function usePalette(): [PaletteKey, (p: PaletteKey) => void] {
  const [key, setKey] = useState<PaletteKey>(stored)
  useEffect(() => {
    const sync = () => setKey(stored())
    window.addEventListener(EVENT, sync)
    window.addEventListener("storage", sync)
    return () => {
      window.removeEventListener(EVENT, sync)
      window.removeEventListener("storage", sync)
    }
  }, [])
  const set = (p: PaletteKey) => {
    savePalette(p)
    setKey(p)
    window.dispatchEvent(new Event(EVENT))
  }
  return [key, set]
}

export function PaletteSelect() {
  const [key, set] = usePalette()
  return (
    <Select value={key} onValueChange={(v) => set(v as PaletteKey)}>
      <SelectTrigger size="sm" aria-label="热力图配色" className="w-auto"><SelectValue /></SelectTrigger>
      <SelectContent position="popper">
        {PALETTES.map((p) => (
          <SelectItem key={p.key} value={p.key}>
            <span className="flex items-center gap-1.5">
              <span className="flex">{p.bins.map((b) => <span key={b} className={`inline-block h-3 w-2 ${b}`} />)}</span>
              {p.label}
            </span>
          </SelectItem>
        ))}
      </SelectContent>
    </Select>
  )
}

const WEEK = ["一", "二", "三", "四", "五", "六", "日"]

/** "UTC+08:00" from seconds east of UTC. */
export const offsetLabel = (s: number) =>
  `UTC${s < 0 ? "-" : "+"}${String(Math.floor(Math.abs(s) / 3600)).padStart(2, "0")}:${String((Math.abs(s) % 3600) / 60).padStart(2, "0")}`

export function HeatGrid({ values, counts, thin, max, format, countLabel, lowLabel, highLabel, note, scale }: {
  /** [weekday][hour], Monday first; null is no data. */
  values: (number | null)[][]
  /** What stands behind each cell, shown on hover. */
  counts: number[][]
  /** Below this count a cell is marked as thin evidence. */
  thin: number
  /** The top of the scale; values above it take the darkest bin. */
  max: number
  format: (v: number) => string
  countLabel: string
  lowLabel: string
  highLabel: string
  note: string
  /** Fixed: the scale means the same on every node. Relative: the darkest bin is this node's own highest cell. */
  scale: "fixed" | "relative"
}) {
  const [palette] = usePalette()
  const BINS = PALETTES.find((p) => p.key === palette)!.bins
  const edges = BINS.map((_, i) => (max * (i + 1)) / BINS.length)
  const bin = (v: number) => {
    const i = edges.findIndex((e) => v <= e + 1e-9)
    return i === -1 ? BINS.length - 1 : i
  }
  return (
    <div className="space-y-2">
      <div className="overflow-x-auto">
        <div className="grid min-w-[560px] grid-cols-[1.5rem_repeat(24,minmax(0,1fr))] gap-0.5 text-[10px]">
          <span />
          {Array.from({ length: 24 }, (_, i) => <span key={i} className="tnum text-center text-muted-foreground">{i % 3 === 0 ? i : ""}</span>)}
          {WEEK.map((d, di) => (
            <Fragment key={d}>
              <span className="text-muted-foreground">{d}</span>
              {Array.from({ length: 24 }, (_, hi) => {
                const v = values[di]?.[hi] ?? null
                const n = counts[di]?.[hi] ?? 0
                const sparse = n > 0 && n < thin
                const title = `星期${d} ${hi}:00–${hi + 1}:00 · ${v === null ? "无数据" : format(v)} · ${n} ${countLabel}${sparse ? "（样本少）" : ""}`
                return (
                  <span
                    key={hi}
                    title={title}
                    aria-label={title}
                    className={`h-5 rounded-[3px] ${v === null ? "border border-dashed border-border bg-transparent" : BINS[bin(v)]} ${sparse ? "outline-1 outline-offset-[-3px] outline-dotted outline-foreground/60" : ""}`}
                  />
                )
              })}
            </Fragment>
          ))}
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
        <span className="flex items-center gap-1">
          {lowLabel}
          {BINS.map((b) => <span key={b} className={`inline-block h-3 w-4 rounded-[2px] ${b}`} />)}
          {highLabel}
        </span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-4 rounded-[2px] border border-dashed" /> 无数据（不是 0）</span>
        <span className="flex items-center gap-1"><span className={`inline-block h-3 w-4 rounded-[2px] ${BINS[1]} outline-1 outline-offset-[-3px] outline-dotted outline-foreground/60`} /> 样本少</span>
        <span className="rounded border px-1">{scale === "fixed" ? "固定刻度" : "相对刻度：颜色只表示这个节点内的相对高低，红色不代表故障"}</span>
        <span>{note}</span>
      </div>
    </div>
  )
}
