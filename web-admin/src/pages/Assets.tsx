// Enhanced fork: 资产管理. What each VPS costs, what it is expected to bring
// back, what it is for and whether it will be renewed. Cost comes from the
// live node list; the rest from GET /api/assets. Figures are normalised
// recurring amounts converted to the base currency, with the original
// currencies kept as the secondary view; a currency without a rate is named
// and kept out, never converted 1:1 (lib/assets.ts).
import { useMemo, useState } from "react"
import { ArrowRight, ChevronDown, ChevronRight, CircleAlert, Star } from "lucide-react"
import { toast } from "sonner"

import { Segments } from "@/components/common"
import { NodeSearch, searchNodes } from "@/components/pickers"
import { Badge } from "@/components/ui/badge"
import { Card } from "@/components/ui/card"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip"

import { api, type Node } from "@/lib/api"
import { loadAsset, useAssets, useFx } from "@/lib/assetData"
import {
  type CurrencyTotals,
  economics,
  type Economics,
  EMPTY_LISTED,
  INTENTS,
  type Intent,
  type Listed,
  overduePeriods,
  pendingDecision,
  type Rates,
  round2,
  summarize,
  type Summary,
  today,
  type Unified,
  UNUSED,
} from "@/lib/assets"
import { money } from "@/lib/format"
import { dueText, expiryWindow, isExpired, needsRenewal, urgency } from "@/lib/renewal"
import { useSettings } from "@/lib/settings"
import { AssetCalendar } from "@/pages/AssetCalendar"
import { FxButton, FxDialog, RateStatus } from "@/pages/Collections"
import { NodeForm } from "@/pages/NodeDialogs"

export { useAssets }

const fmt = (amount: number | null | undefined, currency: string) =>
  amount === null || amount === undefined ? "—" : money(round2(amount), currency)

const GAIN = "text-emerald-600 dark:text-emerald-400"

/** A monthly net: a gain in green, a cost in the ordinary colour. Self-use is not a failure. */
function Net({ value, currency }: { value: number | null; currency: string }) {
  if (value === null) return <span className="text-muted-foreground">—</span>
  if (round2(value) < 0) return <span className={GAIN}>回血 {fmt(-value, currency)}</span>
  return <>{fmt(value, currency)}</>
}

const percent = (r: number | null) => (r === null ? "—" : `${Math.round(r * 100)}%`)

// ---- summary ----

function Stat({ label, value, sub, tone = "" }: { label: string; value: React.ReactNode; sub?: React.ReactNode; tone?: string }) {
  return (
    <Card className="gap-1 p-4">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`tnum text-xl font-semibold ${tone}`}>{value}</div>
      {sub && <div className="tnum text-xs text-muted-foreground">{sub}</div>}
    </Card>
  )
}

function UnifiedStats({ u }: { u: Unified }) {
  const gain = round2(u.net) < 0
  const b = u.base
  return (
    <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-5">
      <Stat label="月均总成本" value={fmt(u.cost, b)} sub={`年化 ${fmt(u.cost * 12, b)}`} />
      <Stat label="月均预期回血" value={fmt(u.recovery, b)} sub={`年化 ${fmt(u.recovery * 12, b)}`} tone={u.recovery > 0 ? GAIN : ""} />
      <Stat
        label={gain ? "每月净回血" : "每月净支出"}
        value={fmt(Math.abs(u.net), b)}
        sub={`${gain ? "年化净回血" : "年化净支出"} ${fmt(Math.abs(u.net) * 12, b)}`}
        tone={gain ? GAIN : ""}
      />
      <Stat label="回血覆盖率" value={percent(u.coverage)} />
      <Stat
        label="潜在节省"
        value={u.dropping ? <>{fmt(u.savings, b)}<span className="text-xs font-normal text-muted-foreground"> /月</span></> : "—"}
        sub={u.dropping ? `${u.dropping} 台到期不续，已扣除其回血` : "没有标记到期不续的节点"}
      />
    </div>
  )
}

/** The same totals in each original currency, unconverted: the secondary view. */
function Currencies({ totals }: { totals: CurrencyTotals[] }) {
  return (
    <>
    <div className="grid gap-2 md:hidden">
      {totals.map((t) => (
        <div key={t.currency} className="tnum grid grid-cols-3 gap-x-3 rounded-md border px-3 py-2 text-sm">
          <div className="col-span-3 text-xs font-medium">{t.currency}</div>
          <div><div className="text-xs text-muted-foreground">月均成本</div>{fmt(t.cost, t.currency)}</div>
          <div><div className="text-xs text-muted-foreground">月均回血</div>{fmt(t.recovery, t.currency)}</div>
          <div><div className="text-xs text-muted-foreground">差额</div><Net value={t.net} currency={t.currency} /></div>
        </div>
      ))}
    </div>
    <div className="hidden overflow-hidden rounded-md border md:block">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="pl-4">原币种</TableHead>
            <TableHead className="text-right">月均成本</TableHead>
            <TableHead className="text-right">月均回血</TableHead>
            <TableHead className="text-right">差额 /月</TableHead>
            <TableHead className="pr-4 text-right">本币种覆盖率</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody className="tnum">
          {totals.map((t) => (
            <TableRow key={t.currency}>
              <TableCell className="pl-4 font-medium">{t.currency}</TableCell>
              <TableCell className="text-right">{fmt(t.cost, t.currency)}</TableCell>
              <TableCell className="text-right">{fmt(t.recovery, t.currency)}</TableCell>
              <TableCell className="text-right"><Net value={t.net} currency={t.currency} /></TableCell>
              <TableCell className="pr-4 text-right">{percent(t.coverage)}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
    </>
  )
}

function SummaryPanel({ summary, rates, rateLine, onPick }: {
  summary: Summary
  rates: Rates
  rateLine: React.ReactNode
  onPick: (filter: FilterKey) => void
}) {
  const c = summary.counts
  const u = summary.unified
  const [byCurrency, setByCurrency] = useState(false)
  const chips: [FilterKey, string, number, string?][] = [
    ["full", "已覆盖成本", c.full, GAIN],
    ["partial", "部分回血", c.partial],
    ["none", "未回血", c.none],
    ["norate", "缺少汇率", c.norate, "text-near"],
    ["unused", UNUSED, c.unused],
    ["drop", "到期不续", c.drop],
    ["unknown", "未填成本", c.unknown, "text-near"],
    ["unset", "需配置收款日", c.unset, "text-near"],
  ]
  const excluded = c.unknown + c.once + c.unsupported
  const multi = summary.totals.length > 1 || summary.totals.some((t) => t.currency !== rates.base)
  return (
    <div className="space-y-3">
      {summary.totals.length === 0 ? (
        <Card className="p-5 text-sm text-muted-foreground">
          还没有可以合计的成本。在节点编辑的「计费」里填写价格，免费机器在「资产」里确认免费。
        </Card>
      ) : (
        <>
          {u.missing.length > 0 && (
            <div className="flex items-start gap-2 rounded-md border border-near/40 bg-near/5 px-3 py-2 text-sm text-near">
              <CircleAlert className="mt-0.5 size-4 shrink-0" />
              <span>
                合计不完整：缺少 {u.missing.map((m) => `${m.currency}（${m.nodes} 台）`).join("、")} 到 {u.base} 的汇率，这些金额未计入，也没有按 1:1 换算。
              </span>
            </div>
          )}
          <UnifiedStats u={u} />
        </>
      )}
      {rateLine}
      {multi && summary.totals.length > 0 && (
        <div className="space-y-2">
          <button type="button" onClick={() => setByCurrency(!byCurrency)} className="flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground" aria-expanded={byCurrency}>
            {byCurrency ? <ChevronDown className="size-4" /> : <ChevronRight className="size-4" />} 按原币种查看（{summary.totals.length} 种，不换算）
          </button>
          {byCurrency && <Currencies totals={summary.totals} />}
        </div>
      )}
      <div className="flex flex-wrap items-center gap-x-1 gap-y-1 text-sm">
        {chips.filter(([, , n], i) => n > 0 || i < 3).map(([key, label, n, tone]) => (
          <button key={key} type="button" onClick={() => onPick(key)} className="rounded-md px-2 py-0.5 hover:bg-muted">
            <span className="text-muted-foreground">{label}</span> <span className={`tnum font-medium ${n ? tone ?? "" : ""}`}>{n}</span>
          </button>
        ))}
      </div>
      <p className="text-xs leading-relaxed text-muted-foreground">
        按月折算的周期性金额：年付 $60 记为每月 $5，不代表每月实际付款；回血为进行中项目的预期收入，不是到账记录（实际收款见续费日历和节点的收款记录）。
        合计按上面的汇率换算成 {u.base}，原币种金额不变。
        {excluded > 0 && ` 未填成本、一次性付费和周期无法识别的 ${excluded} 台不计入合计。`}
      </p>
    </div>
  )
}

// ---- table ----

type FilterKey =
  | "all" | "full" | "partial" | "none" | "norate" | "unclassified" | "unused" | "important"
  | "pending" | "drop" | "due" | "unknown" | "overdue" | "unset"

type Row = { n: Node; a: Listed; e: Economics }

const FILTERS: [FilterKey, string, (r: Row, days: number) => boolean][] = [
  ["all", "全部", () => true],
  ["full", "已覆盖", (r) => r.e.status === "full"],
  ["partial", "部分回血", (r) => r.e.status === "partial"],
  ["none", "未回血", (r) => r.e.status === "none"],
  ["norate", "缺少汇率", (r) => r.e.missing.length > 0],
  ["unclassified", "未分类", (r) => r.a.purposes.length === 0],
  ["unused", UNUSED, (r) => r.a.purposes.includes(UNUSED)],
  ["important", "重要", (r) => r.a.important],
  ["pending", "待决定", (r) => r.a.intent === "undecided" || r.a.intent === "watch"],
  ["drop", "到期不续", (r) => r.a.intent === "drop"],
  // Expired or due within the reminder window: what the overview lists. The
  // node list keeps 已过期 and 即将到期 apart; here one filter covers both.
  ["due", "需续费", (r, days) => needsRenewal(r.n, days)],
  ["unknown", "未填成本", (r) => r.e.cost.state === "unknown"],
  ["overdue", "收款逾期", (r) => r.a.projects.some((p) => p.status === "active" && overduePeriods(p, today()) > 0)],
  ["unset", "需配置收款日", (r) => r.a.projects.some((p) => p.status === "active" && !p.due)],
]

type SortKey = "net" | "cost" | "ratio-desc" | "ratio-asc" | "expiry" | "provider"
const SORTS: { key: SortKey; label: string }[] = [
  { key: "net", label: "净支出从高到低" },
  { key: "cost", label: "成本从高到低" },
  { key: "ratio-desc", label: "覆盖率从高到低" },
  { key: "ratio-asc", label: "覆盖率从低到高" },
  { key: "expiry", label: "到期最近" },
  { key: "provider", label: "按商家" },
]

/** Nulls last whichever way the column runs. */
function byValue(get: (r: Row) => number | null, desc: boolean) {
  return (x: Row, y: Row) => {
    const a = get(x)
    const b = get(y)
    if (a === null || b === null) return a === null ? (b === null ? 0 : 1) : -1
    return desc ? b - a : a - b
  }
}

// Converted to the base currency, so ¥ and $ sort together; rows without a
// rate sort last rather than by their bare number.
const SORTERS: Record<SortKey, (x: Row, y: Row) => number> = {
  net: byValue((r) => r.e.net ?? r.e.costBase, true),
  cost: byValue((r) => r.e.costBase, true),
  "ratio-desc": byValue((r) => r.e.ratio, true),
  "ratio-asc": byValue((r) => r.e.ratio, false),
  expiry: byValue((r) => r.n.expires_in, false),
  provider: (x, y) => (x.a.provider || "￿").localeCompare(y.a.provider || "￿", "zh-CN"),
}

const ANY = "__any__"

function Picker({ label, value, options, onPick }: { label: string; value: string; options: string[]; onPick: (v: string) => void }) {
  if (options.length < 2 && value === ANY) return null
  return (
    <Select value={value} onValueChange={onPick}>
      <SelectTrigger size="sm" aria-label={label} className="w-auto min-w-24"><SelectValue /></SelectTrigger>
      <SelectContent position="popper">
        <SelectItem value={ANY}>全部{label}</SelectItem>
        {options.map((o) => <SelectItem key={o} value={o}>{o}</SelectItem>)}
      </SelectContent>
    </Select>
  )
}

export function Assets({ nodes, refresh }: { nodes: Node[]; refresh: () => void }) {
  const { assets, error, reload } = useAssets()
  const { fx, rates, reload: reloadFx } = useFx()
  const [fxOpen, setFxOpen] = useState(false)
  const settings = useSettings(true).s
  const days = expiryWindow(settings?.notify_expiry)
  const autoRenew = settings ? settings.auto_renew !== "off" : false
  const [view, setView] = useState<"list" | "calendar">("list")
  const [filter, setFilter] = useState<FilterKey>("all")
  const [sort, setSort] = useState<SortKey>("net")
  const [query, setQuery] = useState("")
  const [provider, setProvider] = useState(ANY)
  const [currency, setCurrency] = useState(ANY)
  const [purpose, setPurpose] = useState(ANY)
  const [editing, setEditing] = useState<number | null>(null)

  const all = useMemo(() => assets ?? {}, [assets])
  const rows: Row[] = useMemo(
    () => nodes.map((n) => { const a = all[n.id] ?? EMPTY_LISTED; return { n, a, e: economics(n, a, rates) } }),
    [nodes, all, rates],
  )
  const summary = useMemo(() => summarize(nodes, all, rates), [nodes, all, rates])
  const providers = [...new Set(rows.map((r) => r.a.provider).filter(Boolean))].sort((a, b) => a.localeCompare(b, "zh-CN"))
  const currencies = [...new Set(rows.flatMap((r) => [r.n.currency, ...r.e.lines.map((l) => l.currency)]).filter(Boolean))].sort()
  const purposes = [...new Set(rows.flatMap((r) => r.a.purposes))]

  const found = new Set(searchNodes(nodes, query).map((n) => n.id))
  const narrowed = rows.filter((r) =>
    found.has(r.n.id)
    && (provider === ANY || r.a.provider === provider)
    && (currency === ANY || r.n.currency === currency || r.e.lines.some((l) => l.currency === currency))
    && (purpose === ANY || r.a.purposes.includes(purpose)))
  const counted = FILTERS.map(([key, label, test]) => ({ key, label, rows: narrowed.filter((r) => test(r, days)) }))
  const shown = [...(counted.find((c) => c.key === filter)?.rows ?? narrowed)]
    .sort((x, y) => SORTERS[sort](x, y) || x.n.name.localeCompare(y.n.name, "zh-CN") || x.n.id - y.n.id)
  const unconverted = shown.some((r) => r.e.missing.length > 0) && (sort === "net" || sort === "cost")

  // The intention changed from the table. The list holds no free text, so the
  // whole record is read first and written back with only this field changed;
  // sending the listed form would erase the notes and services.
  async function setIntent(r: Row, intent: Intent) {
    try {
      const full = await loadAsset(r.n.id)
      await api(`/assets/${r.n.id}`, { method: "PUT", body: JSON.stringify({ ...full, intent }) })
      toast.success(`${r.n.name}：${INTENTS.find((i) => i.key === intent)!.label}`)
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    }
  }

  const editingNode = nodes.find((n) => n.id === editing)
  if (error && !assets) {
    return <Card className="flex-row items-center gap-2 p-5 text-sm text-destructive"><CircleAlert className="size-4" /> {error}</Card>
  }
  // Whole record first, as for the intention: the list carries no free text.
  async function confirmFree(r: Row) {
    try {
      const full = await loadAsset(r.n.id)
      await api(`/assets/${r.n.id}`, { method: "PUT", body: JSON.stringify({ ...full, free: true }) })
      toast.success(`${r.n.name}：已确认为免费`)
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    }
  }

  const rateAttention = summary.unified.missing.length > 0 || summary.unified.used.some((u) => u.rate.stale)
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="text-lg font-semibold">资产管理</h1>
        <FxButton base={rates.base} attention={rateAttention} onClick={() => setFxOpen(true)} />
      </div>
      <SummaryPanel
        summary={summary}
        rates={rates}
        rateLine={<RateStatus fx={fx} rates={rates} used={summary.unified.used} missing={[]} />}
        onPick={(f) => { setView("list"); setFilter(f) }}
      />

      <Card className="gap-0 p-0">
        <div className="flex flex-wrap items-center gap-3 border-b px-4 py-3">
          <Segments label="视图" options={[{ key: "list", label: "资产列表" }, { key: "calendar", label: "收支日历" }]} value={view} onPick={setView} />
          {view === "list" && (
            <div className="flex flex-wrap items-center gap-2 sm:ml-auto">
              <NodeSearch value={query} onChange={setQuery} className="w-40" placeholder="名称/分组" />
              <Picker label="商家" value={provider} options={providers} onPick={setProvider} />
              <Picker label="货币" value={currency} options={currencies} onPick={setCurrency} />
              <Picker label="用途" value={purpose} options={purposes} onPick={setPurpose} />
              <Select value={sort} onValueChange={(v) => setSort(v as SortKey)}>
                <SelectTrigger size="sm" aria-label="排序" className="w-auto"><SelectValue /></SelectTrigger>
                <SelectContent position="popper">
                  {SORTS.map((s) => <SelectItem key={s.key} value={s.key}>{s.label}</SelectItem>)}
                </SelectContent>
              </Select>
            </div>
          )}
        </div>

        {view === "calendar" ? (
          <AssetCalendar nodes={nodes} assets={all} rates={rates} days={days} autoRenew={autoRenew} refresh={() => { refresh(); reload() }} />
        ) : (
          <>
            <div className="border-b px-4 py-2.5">
              <Segments
                label="筛选"
                options={counted
                  .filter((c) => c.key === "all" || c.key === filter || c.rows.length)
                  .map((c) => ({ key: c.key, label: <>{c.label} <span className="tnum ml-0.5 text-xs font-normal">{c.rows.length}</span></> }))}
                value={filter}
                onPick={setFilter}
              />
            </div>
            {!assets ? (
              <p className="px-5 py-6 text-sm text-muted-foreground">加载中…</p>
            ) : shown.length === 0 ? (
              <p className="px-5 py-6 text-sm text-muted-foreground">{nodes.length ? "没有符合条件的节点" : "还没有节点"}</p>
            ) : (
              <>
                <AssetTable rows={shown} base={rates.base} days={days} autoRenew={autoRenew} onOpen={setEditing} onIntent={setIntent} onFree={confirmFree} />
                <AssetCards rows={shown} base={rates.base} days={days} autoRenew={autoRenew} onOpen={setEditing} />
              </>
            )}
            {unconverted && (
              <p className="border-t px-5 py-2.5 text-xs text-muted-foreground">金额按 {rates.base} 换算后排序；缺少汇率的节点排在最后。</p>
            )}
          </>
        )}
      </Card>

      {fxOpen && fx && (
        <FxDialog fx={fx} currencies={currencies} onClose={() => setFxOpen(false)} onSaved={reloadFx} />
      )}

      {editingNode && (
        <NodeForm
          node={editingNode}
          nodes={nodes}
          initialTab="asset"
          onClose={() => setEditing(null)}
          onSaved={() => { refresh(); reload() }}
        />
      )}
    </div>
  )
}

function Purposes({ a }: { a: Listed }) {
  if (a.purposes.length === 0) return <span className="text-xs text-muted-foreground">未分类</span>
  return (
    <div className="flex flex-wrap gap-1">
      {a.purposes.map((p) => (
        <Badge key={p} variant={p === UNUSED ? "outline" : "secondary"} className={p === UNUSED ? "text-near" : ""}>{p}</Badge>
      ))}
    </div>
  )
}

/** Why a row wants attention, each as a short badge with its reason on hover. */
function Flags({ r, days, autoRenew }: { r: Row; days: number; autoRenew: boolean }) {
  const flags: [string, string, string][] = []
  if (r.e.cost.state === "unknown") flags.push(["未填成本", "价格为 0 且未确认免费，不计入合计。如是免费机器，点「确认免费」或在节点「计费」里勾选", "text-near"])
  if (r.e.missing.length) flags.push(["缺少汇率", `没有 ${r.e.missing.join("、")} 的汇率，未计入合计，也不按 1:1 换算`, "text-near"])
  const behind = r.a.projects.filter((p) => p.status === "active" && overduePeriods(p, today()) > 0).length
  if (behind) flags.push(["收款逾期", `${behind} 个回血项目已过收款日未确认`, "text-destructive"])
  const unset = r.a.projects.filter((p) => p.status === "active" && !p.due).length
  if (unset) flags.push(["需配置", `${unset} 个回血项目没有设置下次收款日`, "text-near"])
  if (pendingDecision(r.n, r.a, days)) flags.push(["待决定", `${days} 天内到期，续费意向未定`, "text-near"])
  if (r.a.intent === "drop" && autoRenew) flags.push(["自动顺延", "自动顺延已开启：到期后仍在线会被顺延，与「到期不续」不一致", "text-near"])
  if (flags.length === 0) return null
  return (
    <div className="flex flex-wrap gap-1">
      {flags.map(([label, why, tone]) => (
        <Tooltip key={label}>
          <TooltipTrigger asChild>
            <Badge variant="outline" className={tone}>{label}</Badge>
          </TooltipTrigger>
          <TooltipContent className="max-w-xs">{why}</TooltipContent>
        </Tooltip>
      ))}
    </div>
  )
}

function Expiry({ n, days }: { n: Node; days: number }) {
  if (!n.expires_at) return <span className="text-muted-foreground">—</span>
  const left = n.expires_in
  const tone = left === null || left > days ? "" : isExpired(n) ? "text-destructive" : urgency(left) === "upcoming" ? "" : "text-near"
  return (
    <div>
      <div>{n.expires_at}</div>
      {left !== null && left <= days && <div className={`text-xs ${tone}`}>{dueText(left)}</div>}
    </div>
  )
}

/** The base amount, and the original beneath it when it was converted. */
function Converted({ base, value, original, currency }: { base: string; value: number | null; original: number | null; currency: string }) {
  if (original === null) return <span className="text-muted-foreground">—</span>
  if (value === null) return <span title="缺少汇率，未换算">{fmt(original, currency)} <span className="text-xs text-near">缺汇率</span></span>
  return (
    <>
      {fmt(value, base)}
      {currency !== base && <span className="block text-xs text-muted-foreground">{fmt(original, currency)}</span>}
    </>
  )
}

function CostCell({ e, base, onFree }: { e: Economics; base: string; onFree?: () => void }) {
  const c = e.cost
  if (c.state === "free") {
    return <>{fmt(0, base)}<span className="block text-xs text-muted-foreground">免费</span></>
  }
  if (c.state === "unknown") {
    return (
      <span className="inline-flex flex-col items-end gap-0.5">
        <span className="text-near" title="价格为 0 且未确认免费，不计入合计">未填成本</span>
        {onFree && (
          <button
            type="button"
            onClick={(ev) => { ev.stopPropagation(); onFree() }}
            className="rounded border px-1.5 text-xs text-muted-foreground hover:bg-muted hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
          >
            确认免费
          </button>
        )}
      </span>
    )
  }
  if (c.state === "once") return <span className="text-muted-foreground">一次性</span>
  if (c.state === "unsupported") return <span className="text-muted-foreground">无法识别</span>
  return <Converted base={base} value={e.costBase} original={c.monthly} currency={c.currency} />
}

function RecoveryCell({ e, base }: { e: Economics; base: string }) {
  if (e.lines.length === 0) return <span className="text-muted-foreground">—</span>
  if (e.recoveryBase === null) {
    return <span title="缺少汇率，未换算">{e.lines.map((l) => fmt(l.monthly, l.currency)).join(" + ")} <span className="text-xs text-near">缺汇率</span></span>
  }
  const foreign = e.lines.some((l) => l.currency !== base)
  return (
    <span className={GAIN}>
      {fmt(e.recoveryBase, base)}
      {(foreign || e.lines.length > 1) && (
        <span className="block text-xs text-muted-foreground">{e.lines.length} 项{foreign ? ` · ${e.lines.map((l) => fmt(l.monthly, l.currency)).join(" + ")}` : ""}</span>
      )}
    </span>
  )
}

function AssetTable({ rows, base, days, autoRenew, onOpen, onIntent, onFree }: {
  rows: Row[]
  base: string
  days: number
  autoRenew: boolean
  onOpen: (id: number) => void
  onIntent: (r: Row, intent: Intent) => void
  onFree: (r: Row) => void
}) {
  return (
    <div className="hidden md:block">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="pl-5">节点</TableHead>
            <TableHead>用途</TableHead>
            <TableHead className="text-right">月均成本（{base}）</TableHead>
            <TableHead className="text-right">月均回血</TableHead>
            <TableHead className="text-right">月净支出</TableHead>
            <TableHead className="text-right">覆盖</TableHead>
            <TableHead>续费意向</TableHead>
            <TableHead>到期</TableHead>
            <TableHead className="pr-5">关注</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {rows.map((r) => (
            <TableRow key={r.n.id} className="cursor-pointer" onClick={() => onOpen(r.n.id)}>
              <TableCell className="max-w-48 whitespace-normal pl-5">
                <div className="flex items-center gap-1.5 font-medium">
                  {r.a.important && <Star className="size-3.5 shrink-0 fill-current text-near" aria-label="重要节点" />}
                  <span className="truncate">{r.n.name}</span>
                </div>
                <div className="truncate text-xs text-muted-foreground">{[r.a.provider, r.n.group].filter(Boolean).join(" · ") || "—"}</div>
              </TableCell>
              <TableCell className="max-w-44 whitespace-normal"><Purposes a={r.a} /></TableCell>
              <TableCell className="tnum text-right"><CostCell e={r.e} base={base} onFree={() => onFree(r)} /></TableCell>
              <TableCell className="tnum text-right"><RecoveryCell e={r.e} base={base} /></TableCell>
              <TableCell className="tnum text-right"><Net value={r.e.net} currency={base} /></TableCell>
              <TableCell className="tnum text-right">{r.e.status === "full" && r.e.ratio === null ? <span className={GAIN}>免费</span> : percent(r.e.ratio)}</TableCell>
              <TableCell onClick={(ev) => ev.stopPropagation()}>
                <Select value={r.a.intent} onValueChange={(v) => onIntent(r, v as Intent)}>
                  <SelectTrigger size="sm" aria-label={`${r.n.name} 续费意向`} className="w-28"><SelectValue /></SelectTrigger>
                  <SelectContent position="popper">
                    {INTENTS.map((i) => <SelectItem key={i.key} value={i.key}>{i.label}</SelectItem>)}
                  </SelectContent>
                </Select>
              </TableCell>
              <TableCell className="tnum text-sm"><Expiry n={r.n} days={days} /></TableCell>
              <TableCell className="pr-5 whitespace-normal"><Flags r={r} days={days} autoRenew={autoRenew} /></TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </div>
  )
}

/** The same rows stacked for a phone; tapping one opens the editor. */
function AssetCards({ rows, base, days, autoRenew, onOpen }: { rows: Row[]; base: string; days: number; autoRenew: boolean; onOpen: (id: number) => void }) {
  return (
    <ul className="divide-y md:hidden">
      {rows.map((r) => (
        <li key={r.n.id}>
          <button type="button" onClick={() => onOpen(r.n.id)} className="w-full space-y-2 px-4 py-3 text-left hover:bg-muted/40">
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 font-medium">
                  {r.a.important && <Star className="size-3.5 shrink-0 fill-current text-near" aria-label="重要节点" />}
                  <span className="truncate">{r.n.name}</span>
                </div>
                <div className="truncate text-xs text-muted-foreground">
                  {[r.a.provider, INTENTS.find((i) => i.key === r.a.intent)!.label].filter(Boolean).join(" · ")}
                </div>
              </div>
              <div className="tnum shrink-0 text-right text-sm">
                <div className="font-medium"><Net value={r.e.net} currency={base} /></div>
                <div className="text-xs text-muted-foreground">
                  成本 {r.e.cost.monthly === null ? <CostCell e={r.e} base={base} /> : fmt(r.e.costBase ?? r.e.cost.monthly, r.e.costBase === null ? r.e.cost.currency : base)}
                  {r.e.lines.length > 0 && <> · 回血 {r.e.recoveryBase === null ? "缺汇率" : fmt(r.e.recoveryBase, base)}</>}
                </div>
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
              <Purposes a={r.a} />
              {r.n.expires_at && <span className="tnum text-xs text-muted-foreground">到期 {r.n.expires_at}</span>}
              <Flags r={r} days={days} autoRenew={autoRenew} />
            </div>
          </button>
        </li>
      ))}
    </ul>
  )
}

/** The overview's compact card: unified monthly totals and what needs deciding. */
export function AssetOverview({ nodes, days, go }: { nodes: Node[]; days: number; go: (to: string) => void }) {
  const { assets, error } = useAssets()
  const { rates, fx } = useFx()
  if (error || !assets || !fx) return null
  const summary = summarize(nodes, assets, rates)
  const u = summary.unified
  const pending = nodes.filter((n) => pendingDecision(n, assets[n.id] ?? EMPTY_LISTED, days)).length
  return (
    <Card className="gap-0 p-0">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-b px-5 py-4">
        <h2 className="font-semibold">资产</h2>
        <p className="text-xs text-muted-foreground">按月折算的周期性成本与预期回血，换算为 {u.base}</p>
        <button type="button" onClick={() => go("/admin/assets")} className="ml-auto flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground">
          查看资产管理 <ArrowRight className="size-3.5" />
        </button>
      </div>
      <div className="grid gap-x-6 gap-y-3 px-5 py-4 text-sm sm:grid-cols-[1fr_auto]">
        {summary.totals.length === 0 ? (
          <p className="text-muted-foreground">还没有可合计的成本</p>
        ) : (
          <div className="space-y-2">
            <div className="tnum grid grid-cols-3 gap-x-4 gap-y-0.5">
              <span className="text-xs text-muted-foreground">月均成本</span>
              <span className="text-xs text-muted-foreground">月均预期回血</span>
              <span className="text-xs text-muted-foreground">每月净支出</span>
              <span>{fmt(u.cost, u.base)}</span>
              <span className={u.recovery > 0 ? GAIN : ""}>{fmt(u.recovery, u.base)}</span>
              <span className="font-medium"><Net value={u.net} currency={u.base} /></span>
              <span className="text-xs text-muted-foreground">年化 {fmt(u.cost * 12, u.base)}</span>
              <span className="text-xs text-muted-foreground">年化 {fmt(u.recovery * 12, u.base)}</span>
              <span className="text-xs text-muted-foreground">年化 {fmt(Math.abs(u.net) * 12, u.base)}</span>
            </div>
            {u.missing.length > 0 && (
              <p className="text-xs text-near">不完整：缺少 {u.missing.map((m) => m.currency).join("、")} 汇率的 {u.missing.reduce((n, m) => n + m.nodes, 0)} 台未计入</p>
            )}
            {u.used.some((x) => x.rate.stale) && <p className="text-xs text-near">部分汇率已过期，请在资产管理里更新</p>}
          </div>
        )}
        <div className="flex gap-6 sm:flex-col sm:gap-1.5 sm:text-right">
          <div>
            <span className="text-muted-foreground">到期前待决定 </span>
            <span className={`tnum font-medium ${pending ? "text-near" : ""}`}>{pending}</span>
          </div>
          <div>
            <span className="text-muted-foreground">{UNUSED} </span>
            <span className="tnum font-medium">{summary.counts.unused}</span>
          </div>
        </div>
      </div>
    </Card>
  )
}
