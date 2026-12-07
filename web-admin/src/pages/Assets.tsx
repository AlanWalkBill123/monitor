// Enhanced fork: 资产管理. What each VPS costs, what it is expected to bring
// back, what it is for and whether it will be renewed. Cost comes from the live
// node list; the rest from GET /api/assets. Every figure is a normalised
// recurring amount per currency, never converted (lib/assets.ts).
import { useCallback, useEffect, useMemo, useState } from "react"
import { ArrowRight, CircleAlert, Star } from "lucide-react"
import { toast } from "sonner"

import { Segments } from "@/components/common"
import { NodeSearch, searchNodes } from "@/components/pickers"
import { Badge } from "@/components/ui/badge"
import { Card } from "@/components/ui/card"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip"

import { api, type Node } from "@/lib/api"
import {
  type CurrencyTotals,
  economics,
  type Economics,
  EMPTY_LISTED,
  INTENTS,
  type Intent,
  type Listed,
  pendingDecision,
  round2,
  summarize,
  type Summary,
  UNUSED,
} from "@/lib/assets"
import { money } from "@/lib/format"
import { dueText, expiryWindow, isExpired, needsRenewal, urgency } from "@/lib/renewal"
import { useSettings } from "@/lib/settings"
import { AssetCalendar } from "@/pages/AssetCalendar"
import { loadAsset, loadAssets } from "@/pages/AssetTab"
import { NodeForm } from "@/pages/NodeDialogs"

export function useAssets() {
  const [assets, setAssets] = useState<Record<number, Listed> | null>(null)
  const [error, setError] = useState("")
  const reload = useCallback(() => {
    loadAssets().then(
      (a) => { setAssets(a); setError("") },
      (e: Error) => setError(e.message),
    )
  }, [])
  useEffect(reload, [reload])
  return { assets, error, reload }
}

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

function OneCurrency({ t }: { t: CurrencyTotals }) {
  const gain = round2(t.net) < 0
  return (
    <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-5">
      <Stat label="月均总成本" value={fmt(t.cost, t.currency)} sub={`年化总成本 ${fmt(t.cost * 12, t.currency)}`} />
      <Stat label="月均回血" value={fmt(t.recovery, t.currency)} sub={`年化回血 ${fmt(t.recovery * 12, t.currency)}`} tone={t.recovery > 0 ? GAIN : ""} />
      <Stat
        label={gain ? "每月净回血" : "每月净支出"}
        value={fmt(Math.abs(t.net), t.currency)}
        sub={`${gain ? "年化净回血" : "年化净支出"} ${fmt(Math.abs(t.net) * 12, t.currency)}`}
        tone={gain ? GAIN : ""}
      />
      <Stat label="回血覆盖率" value={percent(t.coverage)} />
      <Stat
        label="潜在节省"
        value={t.dropping ? <>{fmt(t.savings, t.currency)}<span className="text-xs font-normal text-muted-foreground"> /月</span></> : "—"}
        sub={t.dropping ? `${t.dropping} 台到期不续，已扣除其回血` : "没有标记到期不续的节点"}
      />
    </div>
  )
}

function Currencies({ totals }: { totals: CurrencyTotals[] }) {
  return (
    <>
    {/* A phone gets one block per currency rather than a table to scroll sideways. */}
    <div className="grid gap-3 md:hidden">
      {totals.map((t) => (
        <Card key={t.currency} className="tnum grid grid-cols-2 gap-x-4 gap-y-2 p-4 text-sm">
          <div className="col-span-2 font-medium">{t.currency}</div>
          <div><div className="text-xs text-muted-foreground">月均总成本</div>{fmt(t.cost, t.currency)}</div>
          <div><div className="text-xs text-muted-foreground">月均回血</div><span className={t.recovery > 0 ? GAIN : ""}>{fmt(t.recovery, t.currency)}</span></div>
          <div><div className="text-xs text-muted-foreground">每月净支出</div><Net value={t.net} currency={t.currency} /></div>
          <div><div className="text-xs text-muted-foreground">年化净支出</div><Net value={t.net * 12} currency={t.currency} /></div>
          <div><div className="text-xs text-muted-foreground">覆盖率</div>{percent(t.coverage)}</div>
          <div><div className="text-xs text-muted-foreground">潜在节省 /月</div>{t.dropping ? `${fmt(t.savings, t.currency)}（${t.dropping} 台）` : "—"}</div>
        </Card>
      ))}
    </div>
    <Card className="hidden gap-0 overflow-hidden p-0 md:flex">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="pl-5">货币</TableHead>
            <TableHead className="text-right">月均总成本</TableHead>
            <TableHead className="text-right">月均回血</TableHead>
            <TableHead className="text-right">每月净支出</TableHead>
            <TableHead className="text-right">年化净支出</TableHead>
            <TableHead className="text-right">覆盖率</TableHead>
            <TableHead className="pr-5 text-right">潜在节省 /月</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody className="tnum">
          {totals.map((t) => (
            <TableRow key={t.currency}>
              <TableCell className="pl-5 font-medium">{t.currency}</TableCell>
              <TableCell className="text-right">{fmt(t.cost, t.currency)}</TableCell>
              <TableCell className={`text-right ${t.recovery > 0 ? GAIN : ""}`}>{fmt(t.recovery, t.currency)}</TableCell>
              <TableCell className="text-right"><Net value={t.net} currency={t.currency} /></TableCell>
              <TableCell className="text-right"><Net value={t.net * 12} currency={t.currency} /></TableCell>
              <TableCell className="text-right">{percent(t.coverage)}</TableCell>
              <TableCell className="pr-5 text-right">{t.dropping ? `${fmt(t.savings, t.currency)}（${t.dropping} 台）` : "—"}</TableCell>
            </TableRow>
          ))}
        </TableBody>
      </Table>
    </Card>
    </>
  )
}

function SummaryPanel({ summary, onPick }: { summary: Summary; onPick: (filter: FilterKey) => void }) {
  const c = summary.counts
  const chips: [FilterKey, string, number, string?][] = [
    ["full", "已覆盖成本", c.full, GAIN],
    ["partial", "部分回血", c.partial],
    ["none", "未回血", c.none],
    ["mixed", "币种不同", c.mixed],
    ["unused", UNUSED, c.unused],
    ["drop", "到期不续", c.drop],
    ["unknown", "未填成本", c.unknown, "text-near"],
  ]
  return (
    <div className="space-y-3">
      {summary.totals.length === 0 ? (
        <Card className="p-5 text-sm text-muted-foreground">
          还没有可以合计的成本。在节点编辑的「计费」里填写价格，免费机器在「资产」里确认免费。
        </Card>
      ) : summary.totals.length === 1 ? (
        <OneCurrency t={summary.totals[0]} />
      ) : (
        <Currencies totals={summary.totals} />
      )}
      <div className="flex flex-wrap items-center gap-x-1 gap-y-1 text-sm">
        {chips.filter(([, , n], i) => n > 0 || i < 3).map(([key, label, n, tone]) => (
          <button key={key} type="button" onClick={() => onPick(key)} className="rounded-md px-2 py-0.5 hover:bg-muted">
            <span className="text-muted-foreground">{label}</span> <span className={`tnum font-medium ${n ? tone ?? "" : ""}`}>{n}</span>
          </button>
        ))}
      </div>
      <p className="text-xs leading-relaxed text-muted-foreground">
        按月折算的周期性金额：年付 $60 记为每月 $5，不代表每月实际付款；回血为预期收入，不是到账记录。
        各币种分别合计，不做汇率换算。
        {c.unknown + c.once + c.unsupported > 0 && ` 未填成本、一次性付费和周期无法识别的 ${c.unknown + c.once + c.unsupported} 台不计入合计。`}
        {c.mixed > 0 && ` ${c.mixed} 台成本与回血币种不同，成本和回血分别计入各自币种，覆盖率按币种计算。`}
      </p>
    </div>
  )
}

// ---- table ----

type FilterKey =
  | "all" | "full" | "partial" | "none" | "mixed" | "unclassified" | "unused" | "important"
  | "pending" | "drop" | "due" | "unknown"

type Row = { n: Node; a: Listed; e: Economics }

const FILTERS: [FilterKey, string, (r: Row, days: number) => boolean][] = [
  ["all", "全部", () => true],
  ["full", "已覆盖", (r) => r.e.status === "full"],
  ["partial", "部分回血", (r) => r.e.status === "partial"],
  ["none", "未回血", (r) => r.e.status === "none"],
  ["mixed", "币种不同", (r) => r.e.status === "mixed"],
  ["unclassified", "未分类", (r) => r.a.purposes.length === 0],
  ["unused", UNUSED, (r) => r.a.purposes.includes(UNUSED)],
  ["important", "重要", (r) => r.a.important],
  ["pending", "待决定", (r) => r.a.intent === "undecided" || r.a.intent === "watch"],
  ["drop", "到期不续", (r) => r.a.intent === "drop"],
  // Expired or due within the reminder window: what the overview lists. The
  // node list keeps 已过期 and 即将到期 apart; here one filter covers both.
  ["due", "需续费", (r, days) => needsRenewal(r.n, days)],
  ["unknown", "未填成本", (r) => r.e.cost.state === "unknown"],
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

const SORTERS: Record<SortKey, (x: Row, y: Row) => number> = {
  net: byValue((r) => r.e.net ?? r.e.cost.monthly, true),
  cost: byValue((r) => r.e.cost.monthly, true),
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
    () => nodes.map((n) => { const a = all[n.id] ?? EMPTY_LISTED; return { n, a, e: economics(n, a) } }),
    [nodes, all],
  )
  const summary = useMemo(() => summarize(nodes, all), [nodes, all])
  const providers = [...new Set(rows.map((r) => r.a.provider).filter(Boolean))].sort((a, b) => a.localeCompare(b, "zh-CN"))
  const currencies = [...new Set(rows.flatMap((r) => [r.n.currency, r.e.recovery?.currency ?? ""]).filter(Boolean))].sort()
  const purposes = [...new Set(rows.flatMap((r) => r.a.purposes))]

  const found = new Set(searchNodes(nodes, query).map((n) => n.id))
  const narrowed = rows.filter((r) =>
    found.has(r.n.id)
    && (provider === ANY || r.a.provider === provider)
    && (currency === ANY || r.n.currency === currency || r.e.recovery?.currency === currency)
    && (purpose === ANY || r.a.purposes.includes(purpose)))
  const counted = FILTERS.map(([key, label, test]) => ({ key, label, rows: narrowed.filter((r) => test(r, days)) }))
  const shown = [...(counted.find((c) => c.key === filter)?.rows ?? narrowed)]
    .sort((x, y) => SORTERS[sort](x, y) || x.n.name.localeCompare(y.n.name, "zh-CN") || x.n.id - y.n.id)
  const mixedCurrencies = new Set(shown.map((r) => r.n.currency)).size > 1 && sort !== "expiry" && sort !== "provider"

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
  return (
    <div className="space-y-4">
      <SummaryPanel summary={summary} onPick={(f) => { setView("list"); setFilter(f) }} />

      <Card className="gap-0 p-0">
        <div className="flex flex-wrap items-center gap-3 border-b px-4 py-3">
          <Segments label="视图" options={[{ key: "list", label: "资产列表" }, { key: "calendar", label: "续费日历" }]} value={view} onPick={setView} />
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
          <AssetCalendar nodes={nodes} assets={all} days={days} autoRenew={autoRenew} refresh={() => { refresh(); reload() }} />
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
                <AssetTable rows={shown} days={days} autoRenew={autoRenew} onOpen={setEditing} onIntent={setIntent} />
                <AssetCards rows={shown} days={days} autoRenew={autoRenew} onOpen={setEditing} />
              </>
            )}
            {mixedCurrencies && (
              <p className="border-t px-5 py-2.5 text-xs text-muted-foreground">列表含多个币种，按金额数值排序，未做汇率换算；可用货币筛选。</p>
            )}
          </>
        )}
      </Card>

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
  if (r.e.cost.state === "unknown") flags.push(["未填成本", "价格为空且未确认免费，不计入合计", "text-near"])
  if (r.e.status === "mixed") flags.push(["币种不同", `成本 ${r.e.cost.currency}，回血 ${r.e.recovery!.currency}，不换算`, "text-muted-foreground"])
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

function CostCell({ e }: { e: Economics }) {
  const c = e.cost
  if (c.state === "unknown") return <span className="text-near">未填</span>
  if (c.state === "once") return <span className="text-muted-foreground">一次性</span>
  if (c.state === "unsupported") return <span className="text-muted-foreground">无法识别</span>
  return <>{fmt(c.monthly, c.currency)}</>
}

function AssetTable({ rows, days, autoRenew, onOpen, onIntent }: {
  rows: Row[]
  days: number
  autoRenew: boolean
  onOpen: (id: number) => void
  onIntent: (r: Row, intent: Intent) => void
}) {
  return (
    <div className="hidden md:block">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="pl-5">节点</TableHead>
            <TableHead>用途</TableHead>
            <TableHead className="text-right">月均成本</TableHead>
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
              <TableCell className="tnum text-right"><CostCell e={r.e} /></TableCell>
              <TableCell className="tnum text-right">
                {r.e.recovery ? <span className={GAIN}>{fmt(r.e.recovery.monthly, r.e.recovery.currency)}</span> : <span className="text-muted-foreground">—</span>}
              </TableCell>
              <TableCell className="tnum text-right"><Net value={r.e.net} currency={r.e.cost.currency} /></TableCell>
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
function AssetCards({ rows, days, autoRenew, onOpen }: { rows: Row[]; days: number; autoRenew: boolean; onOpen: (id: number) => void }) {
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
                <div className="font-medium"><Net value={r.e.net} currency={r.e.cost.currency} /></div>
                <div className="text-xs text-muted-foreground">
                  成本 <CostCell e={r.e} />{r.e.recovery && <> · 回血 {fmt(r.e.recovery.monthly, r.e.recovery.currency)}</>}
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

/** The overview's compact card: this month's totals and what needs deciding. */
export function AssetOverview({ nodes, days, go }: { nodes: Node[]; days: number; go: (to: string) => void }) {
  const { assets, error } = useAssets()
  if (error || !assets) return null
  const summary = summarize(nodes, assets)
  const pending = nodes.filter((n) => pendingDecision(n, assets[n.id] ?? EMPTY_LISTED, days)).length
  return (
    <Card className="gap-0 p-0">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-b px-5 py-4">
        <h2 className="font-semibold">资产</h2>
        <p className="text-xs text-muted-foreground">按月折算的周期性成本与预期回血，各币种分别合计</p>
        <button type="button" onClick={() => go("/admin/assets")} className="ml-auto flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground">
          查看资产管理 <ArrowRight className="size-3.5" />
        </button>
      </div>
      <div className="grid gap-x-6 gap-y-3 px-5 py-4 text-sm sm:grid-cols-[1fr_auto]">
        {summary.totals.length === 0 ? (
          <p className="text-muted-foreground">还没有可合计的成本</p>
        ) : (
          <div className="tnum grid grid-cols-[auto_1fr_1fr_1fr] gap-x-4 gap-y-1.5">
            <span />
            <span className="text-xs text-muted-foreground">月均成本</span>
            <span className="text-xs text-muted-foreground">月均回血</span>
            <span className="text-xs text-muted-foreground">每月净支出</span>
            {summary.totals.map((t) => (
              <div key={t.currency} className="contents">
                <span className="text-xs text-muted-foreground">{t.currency}</span>
                <span>{fmt(t.cost, t.currency)}</span>
                <span className={t.recovery > 0 ? GAIN : ""}>{fmt(t.recovery, t.currency)}</span>
                <span className="font-medium"><Net value={t.net} currency={t.currency} /></span>
              </div>
            ))}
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

