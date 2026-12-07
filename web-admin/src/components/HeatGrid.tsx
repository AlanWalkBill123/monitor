// Enhanced fork: the weekday × hour grid shared by 资源分析 and 网络分析.
// One hue, light to dark (dataviz sequential blue), six bins; dark mode uses
// its own steps so that near zero recedes toward the dark surface. An empty
// cell is dashed, never a colour that reads as zero; a cell with thin
// evidence carries a dotted outline.
import { Fragment } from "react"

const BINS = [
  "bg-[#cce3fd] dark:bg-[#0e3d7e]",
  "bg-[#9dc8f7] dark:bg-[#1757ac]",
  "bg-[#6aabf1] dark:bg-[#2370cd]",
  "bg-[#338ced] dark:bg-[#338ced]",
  "bg-[#2370cd] dark:bg-[#6aabf1]",
  "bg-[#0f4a96] dark:bg-[#b6d5f8]",
]
const WEEK = ["一", "二", "三", "四", "五", "六", "日"]

/** "UTC+08:00" from seconds east of UTC. */
export const offsetLabel = (s: number) =>
  `UTC${s < 0 ? "-" : "+"}${String(Math.floor(Math.abs(s) / 3600)).padStart(2, "0")}:${String((Math.abs(s) % 3600) / 60).padStart(2, "0")}`

export function HeatGrid({ values, counts, thin, max, format, countLabel, lowLabel, highLabel, note }: {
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
}) {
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
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-4 rounded-[2px] bg-[#9dc8f7] outline-1 outline-offset-[-3px] outline-dotted outline-foreground/60 dark:bg-[#1757ac]" /> 样本少</span>
        <span>{note}</span>
      </div>
    </div>
  )
}
