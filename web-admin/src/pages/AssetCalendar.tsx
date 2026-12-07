// Enhanced fork: the renewal calendar on 资产管理. Dates come from each node's
// stored expiry; later ones are projected one billing cycle at a time and
// labelled 预计 (lib/assets.ts `renewalsIn`). Renewing goes through the
// overview's RenewDialog, the same guarded write as 总览 → 已续费. Nothing here
// renews, cancels or changes anything by itself.
import { useState } from "react"
import { ChevronLeft, ChevronRight, RefreshCw } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"

import type { Node } from "@/lib/api"
import { type Asset, type Due, monthEnd, monthTotals, renewalsIn, round2 } from "@/lib/assets"
import { money } from "@/lib/format"
import { nextExpiry } from "@/lib/renewal"
import { cycleLabel, RenewDialog } from "@/pages/Dashboard"

const WEEK = ["一", "二", "三", "四", "五", "六", "日"]

/** Today in the browser's calendar, YYYY-MM-DD. */
function today(): string {
  const d = new Date()
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`
}

function chipClass(d: Due) {
  if (d.drop) return "border-dashed text-muted-foreground line-through"
  if (d.once) return "border-dashed text-muted-foreground"
  if (d.projected) return "border-dashed"
  return "border-foreground/30 bg-secondary"
}

export function AssetCalendar({ nodes, assets, days, autoRenew, refresh }: {
  nodes: Node[]
  assets: Record<number, Asset>
  days: number
  autoRenew: boolean
  refresh: () => void
}) {
  const now = today()
  const [year, setYear] = useState(Number(now.slice(0, 4)))
  const [month, setMonth] = useState(Number(now.slice(5, 7)))
  const [picked, setPicked] = useState<string | null>(null)
  const [renewing, setRenewing] = useState<Node | null>(null)
  const step = (by: number) => {
    const m = month - 1 + by
    setYear(year + Math.floor(m / 12))
    setMonth(((m % 12) + 12) % 12 + 1)
    setPicked(null)
  }

  const dues = renewalsIn(nodes, assets, year, month)
  const totals = monthTotals(dues)
  const byDay = new Map<string, Due[]>()
  for (const d of dues) byDay.set(d.date, [...(byDay.get(d.date) ?? []), d])
  const last = Number(monthEnd(year, month).slice(8))
  // Monday first: getUTCDay is 0 on Sunday.
  const lead = (new Date(Date.UTC(year, month - 1, 1)).getUTCDay() + 6) % 7
  const cells = [...Array(lead).fill(null), ...Array.from({ length: last }, (_, i) => i + 1)]
  // Filled out to whole weeks, so the grid has no gap after the last day.
  while (cells.length % 7) cells.push(null)
  const iso = (day: number) => `${year}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`
  const listed = picked ? byDay.get(picked) ?? [] : dues

  return (
    <div className="space-y-4 p-4">
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="outline" size="icon" className="size-8" aria-label="上个月" onClick={() => step(-1)}><ChevronLeft /></Button>
        <div className="tnum w-28 text-center font-medium whitespace-nowrap">{year} 年 {month} 月</div>
        <Button variant="outline" size="icon" className="size-8" aria-label="下个月" onClick={() => step(1)}><ChevronRight /></Button>
        <Button variant="ghost" size="sm" onClick={() => { setYear(Number(now.slice(0, 4))); setMonth(Number(now.slice(5, 7))); setPicked(null) }}>本月</Button>
        <div className="tnum flex flex-wrap items-center gap-x-3 gap-y-1 text-sm sm:ml-auto">
          <span className="text-muted-foreground">本月预计续费</span>
          {totals.sums.length === 0 ? <span>—</span> : totals.sums.map((s) => (
            <span key={s.currency} className="font-medium">{money(round2(s.amount), s.currency)}<span className="text-xs font-normal text-muted-foreground">（{s.count} 笔）</span></span>
          ))}
          {totals.unknown > 0 && <span className="text-xs text-near">另有 {totals.unknown} 笔未填成本</span>}
          {totals.dropping > 0 && <span className="text-xs text-muted-foreground">{totals.dropping} 台到期不续未计入</span>}
        </div>
      </div>

      <div className="grid grid-cols-7 gap-px overflow-hidden rounded-lg border bg-border text-sm">
        {WEEK.map((w) => <div key={w} className="bg-muted/50 py-1.5 text-center text-xs text-muted-foreground">{w}</div>)}
        {cells.map((day, i) => {
          if (day === null) return <div key={`pad-${i}`} className="bg-background" />
          const date = iso(day)
          const items = byDay.get(date) ?? []
          const isPicked = picked === date
          return (
            <button
              key={date}
              type="button"
              onClick={() => setPicked(isPicked ? null : date)}
              aria-pressed={isPicked}
              aria-label={`${date}，${items.length} 个续费`}
              className={`flex min-h-12 flex-col items-stretch gap-1 bg-background p-1 text-left transition-colors hover:bg-muted/50 sm:min-h-20 sm:p-1.5 ${isPicked ? "ring-2 ring-ring ring-inset" : ""}`}
            >
              <span className={`tnum text-xs ${date === now ? "w-fit rounded bg-foreground px-1 text-background" : "text-muted-foreground"}`}>{day}</span>
              {/* Names from sm up; a phone shows how many and lists them below. */}
              <span className="hidden flex-col gap-0.5 sm:flex">
                {items.slice(0, 3).map((d) => (
                  <span key={`${d.node.id}-${d.date}`} className={`truncate rounded border px-1 text-[11px] leading-4 ${chipClass(d)}`} title={d.node.name}>
                    {d.node.name}
                  </span>
                ))}
                {items.length > 3 && <span className="text-[11px] text-muted-foreground">+{items.length - 3}</span>}
              </span>
              {items.length > 0 && (
                <span className="tnum w-fit rounded-full bg-secondary px-1.5 text-[11px] sm:hidden">{items.length}</span>
              )}
            </button>
          )
        })}
      </div>

      <div className="flex flex-wrap gap-3 text-xs text-muted-foreground">
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-foreground/30 bg-secondary" /> 实际到期日</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-dashed" /> 按周期预计</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-dashed line-through" /> 到期不续</span>
      </div>

      <div className="rounded-lg border">
        <div className="border-b px-4 py-2.5 text-sm font-medium">{picked ? `${picked} 的续费` : `${year} 年 ${month} 月的续费`}</div>
        {listed.length === 0 ? (
          <p className="px-4 py-4 text-sm text-muted-foreground">没有续费</p>
        ) : (
          <ul className="divide-y">
            {listed.map((d) => {
              const node = nodes.find((n) => n.id === d.node.id)
              // Only the stored date can be renewed from here: a projected one
              // becomes real by renewing the one before it.
              const renewable = !!node && !d.projected && !d.drop && !d.once && !!nextExpiry(node)
              return (
                <li key={`${d.node.id}-${d.date}`} className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5 text-sm">
                  <span className="tnum w-24 shrink-0 text-muted-foreground">{d.date}</span>
                  <span className="min-w-0 flex-1 basis-32 truncate font-medium">{d.node.name}</span>
                  <span className="tnum text-muted-foreground">
                    {node ? cycleLabel(node.billing_cycle) : ""}
                    {d.amount === null ? (d.once ? "" : " · 未填成本") : ` · ${money(d.amount, d.currency)}`}
                  </span>
                  <span className="flex gap-1">
                    {d.drop ? <Badge variant="outline">到期不续</Badge>
                      : d.once ? <Badge variant="outline">一次性到期</Badge>
                      : d.projected ? <Badge variant="outline" className="border-dashed">预计</Badge>
                      : <Badge variant="secondary">实际</Badge>}
                    {d.drop && autoRenew && <Badge variant="outline" className="text-near" title="到期后若仍在线会被自动顺延">自动顺延已开启</Badge>}
                  </span>
                  {renewable && (
                    <Button size="sm" variant="outline" className="ml-auto" onClick={() => setRenewing(node)}>
                      <RefreshCw /> 已续费
                    </Button>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </div>

      {renewing && (
        <RenewDialog
          seen={renewing}
          live={nodes.find((n) => n.id === renewing.id)}
          days={days}
          refresh={refresh}
          onClose={() => setRenewing(null)}
        />
      )}
    </div>
  )
}
