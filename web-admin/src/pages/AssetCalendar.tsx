// Enhanced fork: the cash-flow calendar on 资产管理 (收支日历). Three kinds of
// entry, kept visibly apart:
// - renewals: a node's stored expiry (实际), later ones projected one billing
//   cycle at a time (预计) by lib/assets.ts `renewalsIn`;
// - collections expected: a recovery project's stored due date, later ones
//   projected on its agreed day (`collectionsIn`); unconfirmed dates before
//   today are 逾期 and stay so;
// - payments received: the records confirmed with 已收款 (GET /api/assets/payments).
// Renewing goes through the overview's RenewDialog and collecting through
// the ReceiveDialog. Nothing here renews, collects or changes anything by
// itself. Totals are converted to the base currency; a currency without a
// rate is named, never converted 1:1.
import { useEffect, useState } from "react"
import { Banknote, ChevronLeft, ChevronRight, RefreshCw } from "lucide-react"

import { Segments } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"

import { api, type Node } from "@/lib/api"
import {
  collectionsIn,
  type Due,
  type Expected,
  type Listed,
  monthEnd,
  monthStart,
  overduePeriods,
  type Rates,
  type Received,
  renewalsIn,
  round2,
  sumIn,
  today,
} from "@/lib/assets"
import { money } from "@/lib/format"
import { nextExpiry } from "@/lib/renewal"
import { ReceiveDialog } from "@/pages/Collections"
import { cycleLabel, RenewDialog } from "@/pages/Dashboard"

const WEEK = ["一", "二", "三", "四", "五", "六", "日"]
const GAIN = "text-emerald-600 dark:text-emerald-400"

type Layer = "all" | "renew" | "collect"

type Entry =
  | { kind: "renew"; date: string; key: string; d: Due }
  | { kind: "expect"; date: string; key: string; x: Expected }
  | { kind: "paid"; date: string; key: string; p: Received; name: string }

function chipClass(e: Entry) {
  if (e.kind === "renew") {
    const d = e.d
    if (d.drop) return "border-dashed text-muted-foreground line-through"
    if (d.once) return "border-dashed text-muted-foreground"
    if (d.projected) return "border-dashed"
    return "border-foreground/30 bg-secondary"
  }
  if (e.kind === "paid") return "border-emerald-600/40 bg-emerald-600/10 text-emerald-700 dark:text-emerald-300"
  if (e.x.overdue) return "border-destructive/60 text-destructive"
  return e.x.projected ? "border-dashed border-emerald-600/50" : "border-emerald-600/50"
}

function chipLabel(e: Entry) {
  if (e.kind === "renew") return e.d.node.name
  if (e.kind === "paid") return `✓ ${e.name}`
  return `${e.x.node.name} · ${e.x.project.name}`
}

/** One line of the month's sums, in the base currency, saying what it could not convert. */
function Sum({ label, s, base, tone = "", extra }: { label: string; s: ReturnType<typeof sumIn>; base: string; tone?: string; extra?: string }) {
  return (
    <div className="space-y-0.5">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`tnum font-medium ${tone}`}>{s.count === 0 && s.unknown === 0 && s.missing.length === 0 ? "—" : money(round2(s.total), base)}</div>
      <div className="text-xs text-muted-foreground">
        {[
          s.count > 0 ? `${s.count} 笔` : "",
          extra ?? "",
          s.unknown > 0 ? `${s.unknown} 笔未填成本` : "",
          s.missing.length > 0 ? `${s.missing.join("、")} 缺汇率未计入` : "",
        ].filter(Boolean).join(" · ")}
      </div>
    </div>
  )
}

export function AssetCalendar({ nodes, assets, rates, days, autoRenew, refresh }: {
  nodes: Node[]
  assets: Record<number, Listed>
  rates: Rates
  days: number
  autoRenew: boolean
  refresh: () => void
}) {
  const now = today()
  const [year, setYear] = useState(Number(now.slice(0, 4)))
  const [month, setMonth] = useState(Number(now.slice(5, 7)))
  const [picked, setPicked] = useState<string | null>(null)
  const [layer, setLayer] = useState<Layer>("all")
  const [renewing, setRenewing] = useState<Node | null>(null)
  const [receiving, setReceiving] = useState<Expected | null>(null)
  const [received, setReceived] = useState<Received[]>([])
  const [paidError, setPaidError] = useState("")
  const [version, setVersion] = useState(0)
  const step = (by: number) => {
    const m = month - 1 + by
    setYear(year + Math.floor(m / 12))
    setMonth(((m % 12) + 12) % 12 + 1)
    setPicked(null)
  }
  useEffect(() => {
    let live = true
    api<{ payments: Received[] }>(`/assets/payments?from=${monthStart(year, month)}&to=${monthEnd(year, month)}`).then(
      (r) => { if (live) { setReceived(r.payments); setPaidError("") } },
      (e: Error) => { if (live) setPaidError(e.message) },
    )
    return () => { live = false }
  }, [year, month, version, assets])

  const dues = renewalsIn(nodes, assets, year, month)
  const expected = collectionsIn(nodes, assets, year, month, now)
  const names = new Map(nodes.map((n) => [n.id, n.name]))
  const entries: Entry[] = [
    ...(layer !== "collect" ? dues.map((d): Entry => ({ kind: "renew", date: d.date, key: `r-${d.node.id}-${d.date}`, d })) : []),
    ...(layer !== "renew" ? expected.map((x): Entry => ({ kind: "expect", date: x.date, key: `e-${x.node.id}-${x.project.id}-${x.date}`, x })) : []),
    ...(layer !== "renew" ? received.map((p): Entry => ({ kind: "paid", date: p.paid_on, key: `p-${p.id}`, p, name: `${names.get(p.node) ?? "已删除节点"} · ${p.project_name}` })) : []),
  ]
  const byDay = new Map<string, Entry[]>()
  for (const e of entries) byDay.set(e.date, [...(byDay.get(e.date) ?? []), e])

  const spend = sumIn(rates, dues.filter((d) => !d.drop && !d.once).map((d) => ({ amount: d.amount, currency: d.currency })))
  const dropping = dues.filter((d) => d.drop).length
  const expect = sumIn(rates, expected.map((x) => ({ amount: x.amount, currency: x.currency })))
  const late = expected.filter((x) => x.overdue).length
  const got = sumIn(rates, received.map((p) => ({ amount: p.amount, currency: p.currency })))
  // Outstanding today, whichever month is shown: every unconfirmed due date
  // before today, on every active project.
  const owed = nodes.flatMap((n) => (assets[n.id]?.projects ?? [])
    .filter((p) => p.status === "active")
    .map((p) => ({ periods: overduePeriods(p, now), amount: p.amount, currency: p.currency }))
    .filter((x) => x.periods > 0))
  const outstanding = sumIn(rates, owed.map((x) => ({ amount: x.amount * x.periods, currency: x.currency })))
  const owedPeriods = owed.reduce((n, x) => n + x.periods, 0)

  const last = Number(monthEnd(year, month).slice(8))
  // Monday first: getUTCDay is 0 on Sunday.
  const lead = (new Date(Date.UTC(year, month - 1, 1)).getUTCDay() + 6) % 7
  const cells = [...Array(lead).fill(null), ...Array.from({ length: last }, (_, i) => i + 1)]
  while (cells.length % 7) cells.push(null)
  const iso = (day: number) => `${year}-${String(month).padStart(2, "0")}-${String(day).padStart(2, "0")}`
  const listed = (picked ? byDay.get(picked) ?? [] : entries).slice().sort((a, b) => a.date.localeCompare(b.date))

  return (
    <div className="space-y-4 p-4">
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="outline" size="icon" className="size-8" aria-label="上个月" onClick={() => step(-1)}><ChevronLeft /></Button>
        <div className="tnum w-28 text-center font-medium whitespace-nowrap">{year} 年 {month} 月</div>
        <Button variant="outline" size="icon" className="size-8" aria-label="下个月" onClick={() => step(1)}><ChevronRight /></Button>
        <Button variant="ghost" size="sm" onClick={() => { setYear(Number(now.slice(0, 4))); setMonth(Number(now.slice(5, 7))); setPicked(null) }}>本月</Button>
        <div className="sm:ml-auto">
          <Segments<Layer> label="显示" options={[{ key: "all", label: "全部" }, { key: "renew", label: "续费" }, { key: "collect", label: "收款" }]} value={layer} onPick={setLayer} />
        </div>
      </div>

      <div className="grid grid-cols-2 gap-3 rounded-lg border bg-muted/30 p-3 text-sm lg:grid-cols-4">
        <Sum label={`本月预计续费支出（${rates.base}）`} s={spend} base={rates.base} extra={dropping ? `${dropping} 台到期不续未计入` : undefined} />
        <Sum label="本月预计收款" s={expect} base={rates.base} tone={expect.count ? GAIN : ""} extra={late ? `其中 ${late} 笔逾期` : undefined} />
        <Sum label="本月已收款（实际）" s={got} base={rates.base} tone={got.count ? GAIN : ""} />
        <Sum
          label="逾期未收（截至今天，全部月份）"
          s={{ ...outstanding, count: owedPeriods }}
          base={rates.base}
          tone={owedPeriods ? "text-destructive" : ""}
          extra={owed.length ? `${owed.length} 个项目` : undefined}
        />
      </div>
      <p className="-mt-2 text-xs text-muted-foreground">
        按日期的实际现金流：续费按整期价格、收款按每期金额计入当天，与资产列表按月折算的数字不同。「预计」为按周期推算，「实际」为已存的到期日或已确认的收款。
        {paidError && <span className="text-destructive"> 收款记录读取失败：{paidError}</span>}
      </p>

      <div className="grid grid-cols-7 gap-px overflow-hidden rounded-lg border bg-border text-sm">
        {WEEK.map((w) => <div key={w} className="bg-muted/50 py-1.5 text-center text-xs text-muted-foreground">{w}</div>)}
        {cells.map((day, i) => {
          if (day === null) return <div key={`pad-${i}`} className="bg-background" />
          const date = iso(day)
          const items = byDay.get(date) ?? []
          const isPicked = picked === date
          const overdue = items.some((e) => e.kind === "expect" && e.x.overdue)
          return (
            <button
              key={date}
              type="button"
              onClick={() => setPicked(isPicked ? null : date)}
              aria-pressed={isPicked}
              aria-label={`${date}，${items.length} 项`}
              className={`flex min-h-12 flex-col items-stretch gap-1 bg-background p-1 text-left transition-colors hover:bg-muted/50 sm:min-h-20 sm:p-1.5 ${isPicked ? "ring-2 ring-ring ring-inset" : ""}`}
            >
              <span className={`tnum text-xs ${date === now ? "w-fit rounded bg-foreground px-1 text-background" : "text-muted-foreground"}`}>{day}</span>
              <span className="hidden flex-col gap-0.5 sm:flex">
                {items.slice(0, 3).map((e) => (
                  <span key={e.key} className={`truncate rounded border px-1 text-[11px] leading-4 ${chipClass(e)}`} title={chipLabel(e)}>
                    {chipLabel(e)}
                  </span>
                ))}
                {items.length > 3 && <span className="text-[11px] text-muted-foreground">+{items.length - 3}</span>}
              </span>
              {items.length > 0 && (
                <span className={`tnum w-fit rounded-full px-1.5 text-[11px] sm:hidden ${overdue ? "bg-destructive/15 text-destructive" : "bg-secondary"}`}>{items.length}</span>
              )}
            </button>
          )
        })}
      </div>

      <div className="flex flex-wrap gap-x-4 gap-y-1.5 text-xs text-muted-foreground">
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-foreground/30 bg-secondary" /> 续费：实际到期日</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-dashed" /> 续费：按周期预计</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-dashed line-through" /> 到期不续</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-emerald-600/50" /> 收款：应收日</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-dashed border-emerald-600/50" /> 收款：按周期预计</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-destructive/60" /> 收款逾期</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-5 rounded border border-emerald-600/40 bg-emerald-600/10" /> 已收款（实际）</span>
      </div>

      <div className="rounded-lg border">
        <div className="border-b px-4 py-2.5 text-sm font-medium">{picked ? `${picked} 的收支` : `${year} 年 ${month} 月的收支`}</div>
        {listed.length === 0 ? (
          <p className="px-4 py-4 text-sm text-muted-foreground">没有续费或收款</p>
        ) : (
          <ul className="divide-y">
            {listed.map((e) => <EntryRow key={e.key} e={e} nodes={nodes} autoRenew={autoRenew} onRenew={setRenewing} onReceive={setReceiving} />)}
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
      {receiving && (
        <ReceiveDialog
          node={receiving.node}
          project={receiving.project}
          onClose={() => setReceiving(null)}
          onDone={() => { refresh(); setVersion(version + 1) }}
        />
      )}
    </div>
  )
}

function EntryRow({ e, nodes, autoRenew, onRenew, onReceive }: {
  e: Entry
  nodes: Node[]
  autoRenew: boolean
  onRenew: (n: Node) => void
  onReceive: (x: Expected) => void
}) {
  if (e.kind === "renew") {
    const d = e.d
    const node = nodes.find((n) => n.id === d.node.id)
    // Only the stored date can be renewed from here: a projected one becomes
    // real by renewing the one before it.
    const renewable = !!node && !d.projected && !d.drop && !d.once && !!nextExpiry(node)
    return (
      <li className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5 text-sm">
        <span className="tnum w-24 shrink-0 text-muted-foreground">{d.date}</span>
        <span className="min-w-0 flex-1 basis-32 truncate font-medium">{d.node.name}</span>
        <span className="tnum text-muted-foreground">
          续费 · {node ? cycleLabel(node.billing_cycle) : ""}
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
          <Button size="sm" variant="outline" className="ml-auto" onClick={() => onRenew(node)}>
            <RefreshCw /> 已续费
          </Button>
        )}
      </li>
    )
  }
  if (e.kind === "paid") {
    const p = e.p
    return (
      <li className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5 text-sm">
        <span className="tnum w-24 shrink-0 text-muted-foreground">{p.paid_on}</span>
        <span className="min-w-0 flex-1 basis-32 truncate font-medium">{e.name}</span>
        <span className={`tnum ${GAIN}`}>收款 · {money(p.amount, p.currency)}</span>
        <span className="tnum text-xs text-muted-foreground">结算 {p.period_from} – {p.period_to}</span>
        <Badge variant="outline" className={`${GAIN} border-emerald-600/40`}>已收款</Badge>
      </li>
    )
  }
  const x = e.x
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5 text-sm">
      <span className="tnum w-24 shrink-0 text-muted-foreground">{x.date}</span>
      <span className="min-w-0 flex-1 basis-32 truncate font-medium">
        {x.node.name} · {x.project.name}
        {x.project.counterparty && <span className="font-normal text-muted-foreground"> · {x.project.counterparty}</span>}
      </span>
      <span className="tnum text-muted-foreground">应收 · {money(x.amount, x.currency)}</span>
      <span className="flex gap-1">
        {x.overdue ? <Badge variant="outline" className="border-destructive/60 text-destructive">逾期</Badge> : null}
        {x.projected ? <Badge variant="outline" className="border-dashed">预计</Badge> : <Badge variant="secondary">应收日</Badge>}
      </span>
      {/* Only the stored due date is confirmed from here: periods are settled in order. */}
      {!x.projected && (
        <Button size="sm" variant={x.overdue ? "default" : "outline"} className="ml-auto" onClick={() => onReceive(x)}>
          <Banknote /> 已收款
        </Button>
      )}
    </li>
  )
}
