// Enhanced fork: 资源分析. What the stored history says about each VPS: how
// much of it is used, how much room it has, whether it is under pressure, and
// what it costs, with the reason for every verdict. Statistics come from
// GET /api/analysis (src/analysis.rs); verdicts and costs from lib/analysis.ts
// and lib/assets.ts. Time series are not drawn here: each node links to its
// status page, whose charts already show them.
import { Fragment, useCallback, useEffect, useMemo, useState } from "react"
import { ChevronDown, ChevronRight, CircleAlert, ExternalLink, RefreshCw, SlidersHorizontal, Star } from "lucide-react"
import { toast } from "sonner"

import { Field, Segments } from "@/components/common"
import { NodeSearch, searchNodes } from "@/components/pickers"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"

import { api, groupsOf, type Node } from "@/lib/api"
import {
  type AnalysisConfig,
  assess,
  type Assessment,
  DEFAULT_CONFIG,
  expectedCellMinutes,
  type Heatmap,
  headroom,
  netAvg,
  type NodeAnalysis,
  RANGES,
  type RangeKey,
  rate,
  summarizeAnalysis,
  TAG_LABEL,
  type Utilization,
  UTILIZATION,
  type Window,
} from "@/lib/analysis"
import { useAssets, useFx } from "@/lib/assetData"
import { economics, type Economics, EMPTY_LISTED, INTENTS, type Listed, type Rates, round2, UNUSED } from "@/lib/assets"
import { bytes, money } from "@/lib/format"

type Data = { window: Window; nodes: Record<string, NodeAnalysis> }
type Row = { n: Node; a: NodeAnalysis; asset: Listed; e: Economics; v: Assessment }

const GAIN = "text-emerald-600 dark:text-emerald-400"
const TONE: Record<Utilization, string> = {
  insufficient: "text-muted-foreground",
  tight: "text-over border-over/40",
  low: "text-near border-near/40",
  roomy: "",
  normal: "",
}

const pct = (v: number | null | undefined) => (v === null || v === undefined ? "—" : `${v < 10 ? v.toFixed(1) : Math.round(v)}%`)
const fmt = (v: number | null | undefined, c: string) => (v === null || v === undefined ? "—" : money(round2(v), c))
const when = (ts: number | null) => (ts ? new Date(ts * 1000).toLocaleString("zh-CN", { hour12: false, month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—")
const unitName = (w: Window | undefined) => (w?.resolution === "minute" ? "分钟均值" : "小时均值")

function useAnalysis(range: RangeKey) {
  const [got, setGot] = useState<{ range: RangeKey; data: Data } | null>(null)
  const [failed, setFailed] = useState<{ range: RangeKey; attempt: number; message: string } | null>(null)
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    let live = true
    api<Data>(`/analysis?range=${range}`).then(
      (data) => { if (live) { setGot({ range, data }); setFailed(null) } },
      (e: Error) => { if (live) setFailed({ range, attempt, message: e.message }) },
    )
    return () => { live = false }
  }, [range, attempt])
  const error = failed && failed.range === range && failed.attempt === attempt ? failed.message : ""
  // The previous range's figures stay on screen, marked as updating, until the
  // new ones arrive; a refusal ends the update with its reason and a retry.
  return { data: got?.data ?? null, error, loading: got?.range !== range && !error, retry: () => setAttempt(attempt + 1), stale: !!got && got.range !== range }
}

function useConfig() {
  const [config, setConfig] = useState<AnalysisConfig>(DEFAULT_CONFIG)
  const reload = useCallback(() => {
    api<{ config: AnalysisConfig }>("/analysis/config").then((r) => setConfig(r.config), () => {})
  }, [])
  useEffect(reload, [reload])
  return { config, reload }
}

function Stat({ label, value, sub, tone = "" }: { label: string; value: React.ReactNode; sub?: React.ReactNode; tone?: string }) {
  return (
    <Card className="gap-1 p-4">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`tnum text-xl font-semibold ${tone}`}>{value}</div>
      {sub && <div className="tnum text-xs text-muted-foreground">{sub}</div>}
    </Card>
  )
}

type SortKey = "verdict" | "cpu" | "mem" | "disk" | "net" | "coverage" | "net-expense"
const SORTS: { key: SortKey; label: string }[] = [
  { key: "verdict", label: "按评估" },
  { key: "cpu", label: "CPU P95 从高到低" },
  { key: "mem", label: "内存 P95 从高到低" },
  { key: "disk", label: "磁盘占用从高到低" },
  { key: "net", label: "网络流量从高到低" },
  { key: "coverage", label: "数据覆盖从低到高" },
  { key: "net-expense", label: "月净支出从高到低" },
]
const ORDER: Record<Utilization, number> = { tight: 0, low: 1, normal: 2, roomy: 3, insufficient: 4 }
const diskPct = (r: Row) => (r.a.stats.disk_used !== null && r.a.disk_total > 0 ? (r.a.stats.disk_used / r.a.disk_total) * 100 : null)
const desc = (get: (r: Row) => number | null) => (x: Row, y: Row) => {
  const a = get(x)
  const b = get(y)
  if (a === null || b === null) return a === null ? (b === null ? 0 : 1) : -1
  return b - a
}
const SORTERS: Record<SortKey, (x: Row, y: Row) => number> = {
  verdict: (x, y) => Number(y.v.review) - Number(x.v.review) || ORDER[x.v.utilization] - ORDER[y.v.utilization],
  cpu: desc((r) => r.a.stats.cpu_p95),
  mem: desc((r) => r.a.stats.mem_p95),
  disk: desc(diskPct),
  net: desc((r) => netAvg(r.a.stats)),
  coverage: (x, y) => x.a.stats.coverage - y.a.stats.coverage,
  "net-expense": desc((r) => r.e.net),
}

const ANY = "__any__"

export function Analysis({ nodes }: { nodes: Node[] }) {
  const [range, setRange] = useState<RangeKey>("30d")
  const { data, error, loading, retry, stale } = useAnalysis(range)
  const { assets } = useAssets()
  const { rates } = useFx()
  const { config, reload: reloadConfig } = useConfig()
  const [verdict, setVerdict] = useState<"all" | Utilization | "review">("all")
  const [group, setGroup] = useState(ANY)
  const [purpose, setPurpose] = useState(ANY)
  const [importance, setImportance] = useState(ANY)
  const [availability, setAvailability] = useState(ANY)
  const [sort, setSort] = useState<SortKey>("verdict")
  const [query, setQuery] = useState("")
  const [open, setOpen] = useState<number | null>(null)
  const [settings, setSettings] = useState(false)

  const rows: Row[] = useMemo(() => {
    if (!data || !assets) return []
    return nodes.flatMap((n) => {
      const a = data.nodes[String(n.id)]
      if (!a) return []
      const asset = assets[n.id] ?? EMPTY_LISTED
      const e = economics(n, asset, rates)
      return [{ n, a, asset, e, v: assess(n, a, asset, e, config, data.window) }]
    })
  }, [data, assets, nodes, rates, config])
  const summary = useMemo(() => summarizeAnalysis(rows.map((r) => r.v)), [rows])
  const groups = groupsOf(nodes)
  const purposes = [...new Set(rows.flatMap((r) => r.asset.purposes))]
  const found = new Set(searchNodes(nodes, query).map((n) => n.id))
  const shown = rows
    .filter((r) => found.has(r.n.id)
      && (verdict === "all" || (verdict === "review" ? r.v.review : r.v.utilization === verdict))
      && (group === ANY || (r.n.group ?? "") === group)
      && (purpose === ANY || r.asset.purposes.includes(purpose))
      && (importance === ANY || (importance === "important") === r.asset.important)
      && (availability === ANY || (availability === "enough") === (r.v.utilization !== "insufficient")))
    .sort((x, y) => SORTERS[sort](x, y) || x.n.name.localeCompare(y.n.name, "zh-CN"))
  const w = data?.window

  const failure = error && (
    <Card className="flex-row flex-wrap items-center gap-2 p-4 text-sm">
      <CircleAlert className="size-4 text-destructive" />
      <span className="text-destructive">{error}</span>
      {stale && <span className="text-muted-foreground">下面仍是上一个范围的结果。</span>}
      <Button size="sm" variant="outline" className="ml-auto" onClick={retry}><RefreshCw /> 重试</Button>
    </Card>
  )
  const head = (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h1 className="text-lg font-semibold">资源分析</h1>
      <div className="flex flex-wrap items-center gap-2">
        <Segments<RangeKey> label="分析范围" options={RANGES.map((r) => ({ key: r.key, label: r.label }))} value={range} onPick={setRange} />
        <Button variant="outline" size="sm" onClick={() => setSettings(true)}><SlidersHorizontal /> 评估设置</Button>
      </div>
    </div>
  )
  if (error && !data) {
    return (
      <div className="space-y-4">
        {head}
        {failure}
        {settings && <ConfigDialog config={config} nodes={nodes} onClose={() => setSettings(false)} onSaved={reloadConfig} />}
      </div>
    )
  }
  return (
    <div className="space-y-4">
      {head}

      {failure}
      {w && <WindowNote w={w} loading={loading} />}

      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-6">
        <Stat label="节点总数" value={summary.total} />
        <Stat label="数据充足" value={summary.enough} sub={`覆盖 ≥ ${config.min_coverage}%`} />
        <Stat label="低利用率候选" value={summary.low} tone={summary.low ? "text-near" : ""} />
        <Stat label="资源压力" value={summary.tight} tone={summary.tight ? "text-over" : ""} />
        <Stat label="数据不足" value={summary.insufficient} />
        <Stat
          label="续费评估候选"
          value={summary.review ? <>{fmt(summary.reviewNet, rates.base)}<span className="text-xs font-normal text-muted-foreground"> /月</span></> : "—"}
          sub={summary.review
            ? `${summary.review} 台 · 支出 ${fmt(summary.reviewGross, rates.base)} − 回血 ${fmt(summary.reviewLost, rates.base)}${summary.reviewIncomplete ? ` · ${summary.reviewIncomplete} 台缺汇率或成本未计入` : ""}`
            : "没有候选"}
        />
      </div>
      <p className="text-xs leading-relaxed text-muted-foreground">
        评估只供参考，不会修改节点、用途、计费或续费意向。续费评估候选已排除重要、备用、免费、已覆盖成本、已标记到期不续和手动排除的节点；金额为按月折算的 {rates.base}，已标记到期不续的节省见资产管理，这里不重复计算。
      </p>

      <Card className="gap-0 p-0">
        <div className="space-y-2 border-b px-4 py-3">
          <Segments
            label="评估"
            options={[
              { key: "all", label: <>全部 <span className="tnum text-xs">{rows.length}</span></> },
              { key: "review", label: <>续费评估候选 <span className="tnum text-xs">{summary.review}</span></> },
              ...(Object.keys(UTILIZATION) as Utilization[]).map((k) => ({
                key: k,
                label: <>{UTILIZATION[k]} <span className="tnum text-xs">{rows.filter((r) => r.v.utilization === k).length}</span></>,
              })),
            ]}
            value={verdict}
            onPick={setVerdict}
          />
          <div className="flex flex-wrap items-center gap-2">
            <NodeSearch value={query} onChange={setQuery} className="w-40" placeholder="名称/分组" />
            <Picker label="分组" value={group} onPick={setGroup} options={groups.map((g) => [g, g])} />
            <Picker label="用途" value={purpose} onPick={setPurpose} options={purposes.map((p) => [p, p])} />
            <Picker label="重要性" value={importance} onPick={setImportance} options={[["important", "重要节点"], ["normal", "非重要"]]} />
            <Picker label="数据" value={availability} onPick={setAvailability} options={[["enough", "数据充足"], ["short", "数据不足"]]} />
            <Select value={sort} onValueChange={(v) => setSort(v as SortKey)}>
              <SelectTrigger size="sm" aria-label="排序" className="w-auto sm:ml-auto"><SelectValue /></SelectTrigger>
              <SelectContent position="popper">{SORTS.map((s) => <SelectItem key={s.key} value={s.key}>{s.label}</SelectItem>)}</SelectContent>
            </Select>
          </div>
        </div>
        {!data || !assets ? (
          <p className="px-5 py-6 text-sm text-muted-foreground">加载中…</p>
        ) : shown.length === 0 ? (
          <p className="px-5 py-6 text-sm text-muted-foreground">没有符合条件的节点</p>
        ) : (
          <>
            <AnalysisTable rows={shown} rates={rates} w={data.window} range={range} open={open} onOpen={(id) => setOpen(open === id ? null : id)} />
            <AnalysisCards rows={shown} rates={rates} w={data.window} range={range} open={open} onOpen={(id) => setOpen(open === id ? null : id)} />
          </>
        )}
      </Card>

      {settings && (
        <ConfigDialog config={config} nodes={nodes} onClose={() => setSettings(false)} onSaved={reloadConfig} />
      )}
    </div>
  )
}

function Picker({ label, value, options, onPick }: { label: string; value: string; options: [string, string][]; onPick: (v: string) => void }) {
  if (options.length === 0) return null
  return (
    <Select value={value} onValueChange={onPick}>
      <SelectTrigger size="sm" aria-label={label} className="w-auto min-w-24"><SelectValue /></SelectTrigger>
      <SelectContent position="popper">
        <SelectItem value={ANY}>全部{label}</SelectItem>
        {options.map(([k, l]) => <SelectItem key={k} value={k}>{l}</SelectItem>)}
      </SelectContent>
    </Select>
  )
}

function WindowNote({ w, loading }: { w: Window; loading: boolean }) {
  return (
    <div className="space-y-1 text-xs leading-relaxed text-muted-foreground">
      <p>
        统计 {new Date(w.since * 1000).toLocaleDateString("zh-CN")} 起的 {w.days} 天，
        {w.resolution === "minute"
          ? "按分钟记录计算：P95 为分钟均值的 P95；"
          : "按小时汇总计算（每小时按其中的分钟数加权）：P95 为小时均值的 P95，不是瞬时值；"}
        峰值为 Agent 单次上报的最高值；覆盖率 = 有记录的分钟数 ÷ 所选范围的分钟数，离线和缺失时段不按 0 计算。
        {loading && " 正在更新…"}
      </p>
      {w.beyond_retention && (
        <p className="text-near">
          所选 {w.days} 天超过历史保留期（{w.resolution === "minute" ? "分钟记录" : "小时汇总"}只保留 {w.kept_days} 天），只能统计最近 {w.kept_days} 天；覆盖率仍按 {w.days} 天计算，因此不会显示为完整。保留期可在「数据」里调整。
        </p>
      )}
    </div>
  )
}

function Verdict({ v }: { v: Assessment }) {
  return (
    <div className="flex flex-wrap gap-1">
      <Badge variant="outline" className={TONE[v.utilization]}>{UTILIZATION[v.utilization]}</Badge>
      {v.review && <Badge variant="outline" className="border-near/40 text-near">续费评估</Badge>}
      {v.utilization !== "tight" && v.pressure.length > 0 && <Badge variant="outline" className="text-over">有压力</Badge>}
    </div>
  )
}

function Tags({ v }: { v: Assessment }) {
  const shown = v.tags.filter((t) => t !== "recovering" || !v.tags.includes("covered"))
  if (!shown.length) return null
  return (
    <div className="flex flex-wrap gap-1">
      {shown.map((t) => <Badge key={t} variant="secondary" className="font-normal">{TAG_LABEL[t]}</Badge>)}
    </div>
  )
}

function Triple({ avg, p95, peak }: { avg: number | null; p95: number | null; peak?: number | null }) {
  return (
    <div className="tnum">
      <div>{pct(p95)}</div>
      <div className="text-xs text-muted-foreground">均 {pct(avg)}{peak !== undefined && ` · 峰 ${pct(peak)}`}</div>
    </div>
  )
}

function AnalysisTable({ rows, rates, w, range, open, onOpen }: { rows: Row[]; rates: Rates; w: Window; range: RangeKey; open: number | null; onOpen: (id: number) => void }) {
  return (
    <div className="hidden lg:block">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="pl-5">节点</TableHead>
            <TableHead>评估</TableHead>
            <TableHead className="text-right" title={`${unitName(w)} P95；均值；单次上报峰值`}>CPU P95</TableHead>
            <TableHead className="text-right" title={`${unitName(w)} P95；均值`}>内存 P95</TableHead>
            <TableHead className="text-right">磁盘</TableHead>
            <TableHead className="text-right">网络（平均）</TableHead>
            <TableHead className="text-right">覆盖</TableHead>
            <TableHead className="pr-5 text-right">月净支出</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {rows.map((r) => {
            const s = r.a.stats
            const d = diskPct(r)
            const net = netAvg(s)
            const expanded = open === r.n.id
            return (
              <Fragment key={r.n.id}>
                <TableRow className="cursor-pointer" onClick={() => onOpen(r.n.id)} aria-expanded={expanded}>
                  <TableCell className="max-w-52 whitespace-normal pl-5">
                    <div className="flex items-center gap-1.5 font-medium">
                      {expanded ? <ChevronDown className="size-4 shrink-0" /> : <ChevronRight className="size-4 shrink-0" />}
                      {r.asset.important && <Star className="size-3.5 shrink-0 fill-current text-near" aria-label="重要节点" />}
                      <span className="truncate">{r.n.name}</span>
                    </div>
                    <div className="truncate pl-5.5 text-xs text-muted-foreground">
                      {[r.n.group, r.a.cpu_cores ? `${r.a.cpu_cores} 核` : "", r.a.mem_total ? bytes(r.a.mem_total) : ""].filter(Boolean).join(" · ") || "—"}
                    </div>
                  </TableCell>
                  <TableCell className="max-w-56 whitespace-normal"><Verdict v={r.v} /></TableCell>
                  <TableCell className="text-right"><Triple avg={s.cpu_avg} p95={s.cpu_p95} peak={s.cpu_peak} /></TableCell>
                  <TableCell className="text-right"><Triple avg={s.mem_avg} p95={s.mem_p95} /></TableCell>
                  <TableCell className="tnum text-right">
                    <div>{pct(d)}</div>
                    <div className="text-xs text-muted-foreground">{s.disk_growth_per_day !== null ? `${s.disk_growth_per_day >= 0 ? "+" : "−"}${bytes(Math.abs(s.disk_growth_per_day) * 30)}/30天` : "—"}</div>
                  </TableCell>
                  <TableCell className="tnum text-right">
                    <div>{net === null ? "—" : rate(net)}</div>
                    <div className="text-xs text-muted-foreground">峰 {s.rx_peak === null ? "—" : rate(Math.max(s.rx_peak, s.tx_peak ?? 0))}</div>
                  </TableCell>
                  <TableCell className={`tnum text-right ${r.v.utilization === "insufficient" ? "text-near" : ""}`}>{pct(s.coverage * 100)}</TableCell>
                  <TableCell className="tnum pr-5 text-right"><NetCell e={r.e} base={rates.base} /></TableCell>
                </TableRow>
                {expanded && (
                  <TableRow className="hover:bg-transparent">
                    <TableCell colSpan={8} className="bg-muted/20 p-0 whitespace-normal">
                      <Detail r={r} rates={rates} w={w} range={range} />
                    </TableCell>
                  </TableRow>
                )}
              </Fragment>
            )
          })}
        </TableBody>
      </Table>
    </div>
  )
}

function NetCell({ e, base }: { e: Economics; base: string }) {
  if (e.cost.state === "free") return <><span>{fmt(0, base)}</span><span className="block text-xs text-muted-foreground">免费</span></>
  if (e.cost.state === "unknown") return <span className="text-near">未填成本</span>
  if (e.cost.state === "once") return <span className="text-muted-foreground">一次性</span>
  if (e.cost.state === "unsupported") return <span className="text-muted-foreground">周期无法识别</span>
  if (e.net === null) return <span className="text-near" title={`缺少 ${e.missing.join("、")} 汇率`}>缺汇率</span>
  if (round2(e.net) < 0) return <span className={GAIN}>回血 {fmt(-e.net, base)}</span>
  return <>{fmt(e.net, base)}</>
}

function AnalysisCards({ rows, rates, w, range, open, onOpen }: { rows: Row[]; rates: Rates; w: Window; range: RangeKey; open: number | null; onOpen: (id: number) => void }) {
  return (
    <ul className="divide-y lg:hidden">
      {rows.map((r) => {
        const s = r.a.stats
        const net = netAvg(s)
        return (
          <li key={r.n.id}>
            <button type="button" onClick={() => onOpen(r.n.id)} aria-expanded={open === r.n.id} className="w-full space-y-2 px-4 py-3 text-left hover:bg-muted/40">
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-1.5 font-medium">
                    {r.asset.important && <Star className="size-3.5 shrink-0 fill-current text-near" aria-label="重要节点" />}
                    <span className="truncate">{r.n.name}</span>
                  </div>
                  <div className="truncate text-xs text-muted-foreground">{[r.n.group, r.a.cpu_cores ? `${r.a.cpu_cores} 核` : ""].filter(Boolean).join(" · ")}</div>
                </div>
                <div className="tnum shrink-0 text-right text-sm"><NetCell e={r.e} base={rates.base} /></div>
              </div>
              <Verdict v={r.v} />
              <div className="tnum grid grid-cols-4 gap-2 text-xs">
                <div><div className="text-muted-foreground">CPU P95</div>{pct(s.cpu_p95)}</div>
                <div><div className="text-muted-foreground">内存 P95</div>{pct(s.mem_p95)}</div>
                <div><div className="text-muted-foreground">网络</div>{net === null ? "—" : rate(net)}</div>
                <div><div className="text-muted-foreground">覆盖</div>{pct(s.coverage * 100)}</div>
              </div>
            </button>
            {open === r.n.id && <div className="border-t bg-muted/20"><Detail r={r} rates={rates} w={w} range={range} /></div>}
          </li>
        )
      })}
    </ul>
  )
}

// ---- one node ----

function Detail({ r, rates, w, range }: { r: Row; rates: Rates; w: Window; range: RangeKey }) {
  const s = r.a.stats
  const room = headroom(r.a)
  const [heat, setHeat] = useState<{ heatmap: Heatmap; zone: { name: string; offset: number } } | null>(null)
  const [heatError, setHeatError] = useState("")
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    let live = true
    api<{ heatmap: Heatmap; zone: { name: string; offset: number } }>(`/analysis/${r.n.id}?range=${range}`).then(
      (d) => { if (live) { setHeat(d); setHeatError("") } },
      (e: Error) => { if (live) setHeatError(e.message) },
    )
    return () => { live = false }
  }, [r.n.id, range, attempt])
  const unit = unitName(w)
  return (
    <div className="space-y-4 px-5 py-4 text-sm">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <ul className="max-w-3xl list-disc space-y-1 pl-4 text-sm">
          {r.v.reasons.map((x) => <li key={x}>{x}</li>)}
        </ul>
        <a href={`/node/${r.n.id}`} target="_blank" rel="noreferrer" className="inline-flex shrink-0 items-center gap-1 rounded-md border px-2.5 py-1 text-sm hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none">
          查看历史图表 <ExternalLink className="size-3.5" />
        </a>
      </div>
      <Tags v={r.v} />

      <div className="grid gap-4 md:grid-cols-2">
        <Section title="CPU" rows={[
          ["平均", pct(s.cpu_avg)],
          [`P95（${unit}）`, pct(s.cpu_p95)],
          ["记录峰值（单次上报）", pct(s.cpu_peak)],
          ["估计余量（按 P95）", room.cores === null ? "—" : `约 ${room.cores.toFixed(1)} / ${r.a.cpu_cores} 核`],
        ]} />
        <Section title="内存" note="已用 = 总量 − 可用（不含可回收的缓存）" rows={[
          ["平均", pct(s.mem_avg)],
          [`P95（${unit}）`, pct(s.mem_p95)],
          [`最高（${unit}，无瞬时峰值）`, pct(s.mem_max_mean)],
          ["估计余量（按 P95）", room.mem === null ? "—" : `约 ${bytes(room.mem)} / ${bytes(r.a.mem_total)}`],
        ]} />
        <Section title="磁盘（容量）" note="仅容量占用，不代表磁盘 I/O 性能" rows={[
          ["最近记录", s.disk_used === null || !r.a.disk_total ? "—" : `${bytes(s.disk_used)} / ${bytes(r.a.disk_total)}（${pct(diskPct(r))}）`],
          ["剩余", room.disk === null ? "—" : bytes(room.disk)],
          ["增长趋势", s.disk_growth_per_day === null ? "观测不足 2 天" : `${s.disk_growth_per_day >= 0 ? "+" : "−"}${bytes(Math.abs(s.disk_growth_per_day))}/天`],
          ["按趋势写满", room.diskDays === null ? "—" : `约 ${Math.round(room.diskDays)} 天`],
        ]} />
        <Section title="网络" note="吞吐为速率；流量为有记录时段的估算，不是计费流量" rows={[
          ["平均 接收 / 发送", s.rx_avg === null ? "—" : `${rate(s.rx_avg)} / ${rate(s.tx_avg ?? 0)}`],
          ["峰值 接收 / 发送", s.rx_peak === null ? "—" : `${rate(s.rx_peak)} / ${rate(s.tx_peak ?? 0)}`],
          ["观测期流量（约）", s.rx_bytes === null ? "—" : `↓${bytes(s.rx_bytes)} ↑${bytes(s.tx_bytes ?? 0)}`],
        ]} />
      </div>

      <div className="grid gap-4 sm:grid-cols-2">
        <Section title="数据" rows={[
          ["分辨率", w.resolution === "minute" ? "分钟记录" : "小时汇总（分钟加权）"],
          ["覆盖率", `${pct(s.coverage * 100)}（${Math.round(s.observed_minutes / 60)} 小时 / ${w.days * 24} 小时）`],
          ["实际观测", s.first ? `${when(s.first)} – ${when(s.last)}` : "无记录"],
          ["节点添加于", r.a.created_at ? new Date(r.a.created_at * 1000).toLocaleDateString("zh-CN") : "—"],
        ]} />
        <Section title="资产" rows={[
          ["月成本", r.e.cost.state === "free" ? `${fmt(0, rates.base)}（免费）` : r.e.cost.state === "unknown" ? "未填成本" : r.e.costBase === null ? "缺汇率" : fmt(r.e.costBase, rates.base)],
          ["月均预期回血", r.e.lines.length ? (r.e.recoveryBase === null ? "缺汇率" : fmt(r.e.recoveryBase, rates.base)) : "—"],
          ["月净支出", r.e.net === null ? "—" : fmt(r.e.net, rates.base)],
          ["用途 / 意向", `${r.asset.purposes.join("、") || "未分类"} / ${INTENTS.find((i) => i.key === r.asset.intent)!.label}`],
          ...(r.v.savings ? [["不续费的影响", r.v.savings.complete
            ? `省 ${fmt(r.v.savings.gross, rates.base)} − 失去回血 ${fmt(r.v.savings.lost, rates.base)} = 净省 ${fmt(r.v.savings.net, rates.base)}/月`
            : "部分金额缺汇率，无法完整估算"] as [string, string]] : []),
        ]} />
      </div>

      <div className="space-y-2">
        <h4 className="text-sm font-medium">按星期 × 小时的典型利用率</h4>
        {heatError ? (
          <p className="flex flex-wrap items-center gap-2 text-xs">
            <span className="text-destructive">{heatError}</span>
            <Button size="sm" variant="outline" onClick={() => { setHeatError(""); setAttempt(attempt + 1) }}><RefreshCw /> 重试</Button>
          </p>
        )
          : !heat ? <p className="text-xs text-muted-foreground">加载中…</p>
          : <Heatmaps h={heat.heatmap} zone={heat.zone} days={w.days} hourly={w.resolution === "hour"} hasMem={r.a.mem_total > 0} />}
      </div>
      {r.asset.purposes.includes(UNUSED) && <p className="text-xs text-near">已标记「{UNUSED}」。</p>}
    </div>
  )
}

function Section({ title, note, rows }: { title: string; note?: string; rows: [string, React.ReactNode][] }) {
  return (
    <div className="rounded-lg border bg-background p-3">
      <h4 className="text-sm font-medium">{title}</h4>
      {note && <p className="text-xs text-muted-foreground">{note}</p>}
      <dl className="tnum mt-2 space-y-1 text-sm">
        {rows.map(([k, v]) => (
          <div key={k} className="flex justify-between gap-3">
            <dt className="min-w-0 text-muted-foreground">{k}</dt>
            <dd className="shrink-0 text-right">{v}</dd>
          </div>
        ))}
      </dl>
    </div>
  )
}

// ---- heatmap ----

// One hue, light to dark (dataviz sequential blue), six bins; dark mode uses
// its own steps so that near zero recedes toward the dark surface.
const BINS = [
  "bg-[#cce3fd] dark:bg-[#0e3d7e]",
  "bg-[#9dc8f7] dark:bg-[#1757ac]",
  "bg-[#6aabf1] dark:bg-[#2370cd]",
  "bg-[#338ced] dark:bg-[#338ced]",
  "bg-[#2370cd] dark:bg-[#6aabf1]",
  "bg-[#0f4a96] dark:bg-[#b6d5f8]",
]
const WEEK = ["一", "二", "三", "四", "五", "六", "日"]
type Metric = "cpu" | "mem" | "net"

function Heatmaps({ h, zone, days, hourly, hasMem }: { h: Heatmap; zone: { name: string; offset: number }; days: number; hourly: boolean; hasMem: boolean }) {
  const [metric, setMetric] = useState<Metric>("cpu")
  const values = h[metric]
  // CPU and memory on a fixed 0–100% scale; network relative to this node's busiest cell, labelled as such.
  const max = metric === "net" ? Math.max(0, ...values.flat().map((v) => v ?? 0)) : 100
  const expected = expectedCellMinutes(days)
  const label = (v: number) => (metric === "net" ? rate(v) : `${v.toFixed(1)}%`)
  const offset = `UTC${zone.offset < 0 ? "-" : "+"}${String(Math.floor(Math.abs(zone.offset) / 3600)).padStart(2, "0")}:${String(Math.abs(zone.offset) % 3600 / 60).padStart(2, "0")}`
  const edges = metric === "net"
    ? BINS.map((_, i) => (max * (i + 1)) / BINS.length)
    : BINS.map((_, i) => ((i + 1) * 100) / BINS.length)
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3">
        <Segments<Metric>
          label="热力图指标"
          options={[{ key: "cpu", label: "CPU" }, ...(hasMem ? [{ key: "mem" as const, label: "内存" }] : []), { key: "net", label: "网络" }]}
          value={metric}
          onPick={setMetric}
        />
        <span className="text-xs text-muted-foreground">
          时区：{zone.name || "hub 系统时区"}（当前 {offset}）
          {days < 28 && " · 范围少于 4 周，每格只有一两次观测，不足以说明规律"}
          {h.approximate && " · 时区不是整点偏移，小时汇总按起始时刻计入，属近似"}
        </span>
      </div>
      <div className="overflow-x-auto">
        <div className="grid min-w-[560px] grid-cols-[1.5rem_repeat(24,minmax(0,1fr))] gap-0.5 text-[10px]">
          <span />
          {Array.from({ length: 24 }, (_, i) => <span key={i} className="tnum text-center text-muted-foreground">{i % 3 === 0 ? i : ""}</span>)}
          {WEEK.map((d, di) => (
            <Fragment key={d}>
              <span className="text-muted-foreground">{d}</span>
              {Array.from({ length: 24 }, (_, hi) => {
                const v = values[di]?.[hi] ?? null
                const m = h.minutes[di]?.[hi] ?? 0
                const thin = m > 0 && m < expected * 0.5
                const bin = v === null ? -1 : Math.min(BINS.length - 1, edges.findIndex((e) => v <= e + 1e-9) === -1 ? BINS.length - 1 : edges.findIndex((e) => v <= e + 1e-9))
                const title = `星期${d} ${hi}:00–${hi + 1}:00 · ${v === null ? "无数据" : label(v)} · ${m} 分钟记录${thin ? "（样本少）" : ""}`
                return (
                  <span
                    key={hi}
                    title={title}
                    aria-label={title}
                    className={`h-5 rounded-[3px] ${v === null ? "border border-dashed border-border bg-transparent" : BINS[bin]} ${thin ? "outline-1 outline-offset-[-3px] outline-dotted outline-foreground/60" : ""}`}
                  />
                )
              })}
            </Fragment>
          ))}
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
        <span className="flex items-center gap-1">
          {metric === "net" ? "0" : "0%"}
          {BINS.map((b) => <span key={b} className={`inline-block h-3 w-4 rounded-[2px] ${b}`} />)}
          {metric === "net" ? `${rate(max)}（本节点最忙的格子，接收+发送）` : "100%"}
        </span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-4 rounded-[2px] border border-dashed" /> 无数据（不是 0）</span>
        <span className="flex items-center gap-1"><span className="inline-block h-3 w-4 rounded-[2px] bg-[#9dc8f7] outline-1 outline-offset-[-3px] outline-dotted outline-foreground/60 dark:bg-[#1757ac]" /> 样本少</span>
        <span>每格为该时段{hourly ? "小时汇总" : "分钟记录"}的加权平均{metric === "net" ? "吞吐，不是带宽占用率" : ""}</span>
      </div>
    </div>
  )
}

// ---- settings ----

function ConfigDialog({ config, nodes, onClose, onSaved }: { config: AnalysisConfig; nodes: Node[]; onClose: () => void; onSaved: () => void }) {
  const [c, setC] = useState(config)
  const [busy, setBusy] = useState(false)
  const num = (k: keyof AnalysisConfig, label: string, hint?: string, scale = 1) => (
    <Field label={label} hint={hint}>
      <Input
        type="number"
        min="0"
        step="any"
        value={String(Math.round(((c[k] as number) / scale) * 100) / 100)}
        onChange={(e) => setC({ ...c, [k]: (Number(e.target.value) || 0) * scale })}
      />
    </Field>
  )
  async function save() {
    setBusy(true)
    try {
      await api("/analysis/config", { method: "PUT", body: JSON.stringify(c) })
      toast.success("评估设置已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const toggle = (id: number) => setC({ ...c, exclude: c.exclude.includes(id) ? c.exclude.filter((x) => x !== id) : [...c.exclude, id] })
  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>评估设置</DialogTitle>
          <DialogDescription>规则见每个节点的说明。默认值偏保守：低 CPU 本身永远不足以建议取消。</DialogDescription>
        </DialogHeader>
        <div className="space-y-5">
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
            {num("min_coverage", "最低数据覆盖率 %", "低于它标为数据不足")}
          </div>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">低利用率候选（全部满足）</h3>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
              {num("low_cpu_p95", "CPU P95 低于 %")}
              {num("low_cpu_avg", "CPU 平均低于 %")}
              {num("low_mem_p95", "内存 P95 低于 %")}
              {num("low_net_avg", "网络平均低于 KB/s", "接收+发送", 1024)}
            </div>
          </section>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">资源偏紧（任一满足）</h3>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {num("tight_cpu_p95", "CPU P95 达到 %")}
              {num("tight_mem_p95", "内存 P95 达到 %")}
              {num("tight_disk", "磁盘占用达到 %", "或按趋势 30 天内写满")}
            </div>
          </section>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">资源余量充足（都满足）</h3>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {num("roomy_cpu_p95", "CPU P95 低于 %")}
              {num("roomy_mem_p95", "内存 P95 低于 %")}
            </div>
          </section>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">不参与续费评估的节点</h3>
            <p className="text-xs text-muted-foreground">重要节点、备用资源、免费、已覆盖成本和到期不续的节点已自动排除。</p>
            <div className="grid max-h-48 grid-cols-2 gap-1 overflow-y-auto rounded-md border p-2 sm:grid-cols-3">
              {nodes.map((n) => (
                <label key={n.id} className="flex cursor-pointer items-center gap-2 truncate text-sm">
                  <input type="checkbox" className="size-4 accent-foreground" checked={c.exclude.includes(n.id)} onChange={() => toggle(n.id)} />
                  <span className="truncate">{n.name}</span>
                </label>
              ))}
            </div>
          </section>
          <Button type="button" variant="ghost" size="sm" onClick={() => setC({ ...DEFAULT_CONFIG, exclude: c.exclude })}>恢复默认阈值</Button>
        </div>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={save} disabled={busy}>{busy ? "保存中…" : "保存"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

