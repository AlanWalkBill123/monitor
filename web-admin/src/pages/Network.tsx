// Enhanced fork: 网络分析. One probe target at a time, the nodes that probe it
// compared on typical latency, spread, recorded TCP failures, peak against
// off-peak and this window against the previous one, with the reason for
// every indicator. Statistics: GET /api/network* (src/network.rs);
// indicators: lib/network.ts; costs: lib/assets.ts. No latency timeline is
// drawn here: each node links to its status page, whose chart shows it.
import { Fragment, useCallback, useEffect, useMemo, useState } from "react"
import { ChevronDown, ChevronRight, CircleAlert, ExternalLink, RefreshCw, SlidersHorizontal, Star } from "lucide-react"
import { toast } from "sonner"

import { Field, Segments } from "@/components/common"
import { HeatGrid, offsetLabel, PaletteSelect } from "@/components/HeatGrid"
import { NodeSearch, searchNodes } from "@/components/pickers"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"

import { api, groupsOf, type Node } from "@/lib/api"
import { useAssets, useFx } from "@/lib/assetData"
import { economics, type Economics, EMPTY_LISTED, INTENTS, type Listed, type Rates, round2 } from "@/lib/assets"
import { money } from "@/lib/format"
import {
  assessNet,
  DEFAULT_NET_CONFIG,
  delta,
  FAMILY_LABEL,
  type Flag,
  FLAG_LABEL,
  ms,
  type NetAssessment,
  type NetConfig,
  NET_RANGES,
  type NetRange,
  type NetStats,
  type NetWindow,
  type NodeResult,
  pct,
  peakLabel,
  type Period,
  PERIODS,
  shared,
  type Target,
} from "@/lib/network"

type Data = { window: NetWindow; task: number; interval: number; series_since: number | null; nodes: Record<string, NodeResult> }
type Row = { n: Node; r: NodeResult; s: NetStats; v: NetAssessment; asset: Listed; e: Economics }

const ANY = "__any__"
const TONE: Partial<Record<Flag, string>> = {
  stable: "text-emerald-600 dark:text-emerald-400 border-emerald-600/40",
  failures: "text-over border-over/40",
  volatile: "text-near border-near/40",
  peak: "text-near border-near/40",
  decline: "text-near border-near/40",
  insufficient: "text-muted-foreground",
  limited: "text-muted-foreground",
}
const fmt = (v: number | null | undefined, c: string) => (v === null || v === undefined ? "—" : money(round2(v), c))
const date = (ts: number | null) => (ts ? new Date(ts * 1000).toLocaleString("zh-CN", { hour12: false, month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—")

function useTargets() {
  const [state, setState] = useState<{ targets: Target[]; config: NetConfig } | null>(null)
  const [error, setError] = useState("")
  const reload = useCallback(() => {
    api<{ targets: Target[]; config: NetConfig }>("/network/targets").then(
      (s) => { setState(s); setError("") },
      (e: Error) => setError(e.message),
    )
  }, [])
  useEffect(reload, [reload])
  return { targets: state?.targets ?? null, config: state?.config ?? DEFAULT_NET_CONFIG, error, reload }
}

function useNetwork(task: number | null, range: NetRange) {
  const [got, setGot] = useState<{ key: string; data: Data } | null>(null)
  const [failed, setFailed] = useState<{ key: string; message: string } | null>(null)
  const [attempt, setAttempt] = useState(0)
  const key = `${task}-${range}-${attempt}`
  useEffect(() => {
    if (task === null) return
    let live = true
    api<Data>(`/network?task=${task}&range=${range}`).then(
      (data) => { if (live) { setGot({ key, data }); setFailed(null) } },
      (e: Error) => { if (live) setFailed({ key, message: e.message }) },
    )
    return () => { live = false }
  }, [task, range, key])
  const error = failed?.key === key ? failed.message : ""
  const current = got && got.key.startsWith(`${task}-${range}-`)
  return { data: current ? got.data : null, stale: got && !current ? got.data : null, error, loading: !current && !error, retry: () => setAttempt(attempt + 1) }
}

function Stat({ label, value, tone = "" }: { label: string; value: React.ReactNode; tone?: string }) {
  return (
    <Card className="gap-1 p-4">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`tnum text-xl font-semibold ${tone}`}>{value}</div>
    </Card>
  )
}

type SortKey = "p50" | "p95" | "spread" | "fail" | "peak" | "coverage" | "cost"
const SORTS: { key: SortKey; label: string }[] = [
  { key: "p50", label: "P50 从低到高" },
  { key: "p95", label: "P95 从低到高" },
  { key: "spread", label: "波动从小到大" },
  { key: "fail", label: "失败率从低到高" },
  { key: "peak", label: "高峰劣化从大到小" },
  { key: "coverage", label: "覆盖从低到高" },
  { key: "cost", label: "月净支出从高到低" },
]
const asc = (get: (r: Row) => number | null) => (x: Row, y: Row) => {
  const a = get(x)
  const b = get(y)
  if (a === null || b === null) return a === null ? (b === null ? 0 : 1) : -1
  return a - b
}
const peakDelta = (r: Row) => (r.r.peak.p50 !== null && r.r.off.p50 !== null ? r.r.peak.p50 - r.r.off.p50 : null)
const SORTERS: Record<SortKey, (x: Row, y: Row) => number> = {
  p50: asc((r) => r.s.p50),
  p95: asc((r) => r.s.p95 ?? r.s.hourly_p95),
  spread: asc((r) => r.s.spread ?? (r.s.hourly_p95 !== null && r.s.p50 !== null ? r.s.hourly_p95 - r.s.p50 : null)),
  fail: asc((r) => r.s.fail_rate),
  peak: asc((r) => { const d = peakDelta(r); return d === null ? null : -d }),
  coverage: asc((r) => r.s.coverage),
  cost: asc((r) => (r.e.net === null ? null : -r.e.net)),
}

export function Network({ nodes }: { nodes: Node[] }) {
  const { targets, config, error: targetError, reload: reloadTargets } = useTargets()
  const [picked, setPicked] = useState<number | null>(null)
  const [range, setRange] = useState<NetRange>("7d")
  const [period, setPeriod] = useState<Period>("all")
  const [family, setFamily] = useState(ANY)
  const [group, setGroup] = useState(ANY)
  const [purpose, setPurpose] = useState(ANY)
  const [flag, setFlag] = useState<"all" | Flag>("all")
  const [availability, setAvailability] = useState(ANY)
  const [sort, setSort] = useState<SortKey>("p50")
  const [query, setQuery] = useState("")
  const [open, setOpen] = useState<number | null>(null)
  const [settings, setSettings] = useState(false)
  const shown = (targets ?? []).filter((t) => family === ANY || t.family === family)
  const task = picked ?? shown.find((t) => t.nodes.length > 0)?.id ?? null
  const target = targets?.find((t) => t.id === task) ?? null
  const { data, stale, error, loading, retry } = useNetwork(task, range)
  const { assets } = useAssets()
  const { rates } = useFx()
  const view = data ?? stale

  const rows: Row[] = useMemo(() => {
    if (!view || !target) return []
    return nodes.flatMap((n) => {
      const r = view.nodes[String(n.id)]
      if (!r) return []
      const asset = assets?.[n.id] ?? EMPTY_LISTED
      return [{ n, r, s: r[period], v: assessNet(r, period, config, view.interval), asset, e: economics(n, asset, rates) }]
    })
  }, [view, target, nodes, assets, rates, period, config])
  const common = shared(rows.map((x) => ({ node: x.n, a: assessNet(x.r, "all", config, view?.interval ?? 60), r: x.r })), config, view?.window.days ?? 7)
  const purposes = [...new Set(rows.flatMap((r) => r.asset.purposes))]
  const found = new Set(searchNodes(nodes, query).map((n) => n.id))
  const list = rows
    .filter((r) => found.has(r.n.id)
      && (group === ANY || (r.n.group ?? "") === group)
      && (purpose === ANY || r.asset.purposes.includes(purpose))
      && (flag === "all" || r.v.flags.includes(flag))
      && (availability === ANY || (availability === "enough") === r.v.sufficient))
    .sort((x, y) => SORTERS[sort](x, y) || x.n.name.localeCompare(y.n.name, "zh-CN"))
  const count = (f: Flag) => rows.filter((r) => r.v.flags.includes(f)).length

  const head = (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <h1 className="text-lg font-semibold">网络分析</h1>
      <div className="flex flex-wrap items-center gap-2">
        <Segments<NetRange> label="分析范围" options={NET_RANGES.map((r) => ({ key: r.key, label: r.label }))} value={range} onPick={setRange} />
        <Button variant="outline" size="sm" onClick={() => setSettings(true)}><SlidersHorizontal /> 高峰与阈值</Button>
      </div>
    </div>
  )
  const dialog = settings && <ConfigDialog config={config} onClose={() => setSettings(false)} onSaved={reloadTargets} />

  if (targetError && !targets) {
    return <div className="space-y-4">{head}<Failure message={targetError} onRetry={reloadTargets} /></div>
  }
  if (targets && targets.length === 0) {
    return (
      <div className="space-y-4">
        {head}
        <Card className="p-5 text-sm text-muted-foreground">
          还没有探测目标。网络分析只读取已有的 TCP 探测记录，不会自己创建目标或开启探测。可以在 <a className="underline underline-offset-2" href="/admin/ping">延迟</a> 页添加。
        </Card>
      </div>
    )
  }
  return (
    <div className="space-y-4">
      {head}
      <Card className="gap-3 p-4">
        <div className="flex flex-wrap items-center gap-2">
          <Select value={task === null ? "" : String(task)} onValueChange={(v) => { setPicked(Number(v)); setOpen(null) }}>
            <SelectTrigger size="sm" aria-label="探测目标" className="w-auto min-w-48"><SelectValue placeholder="选择探测目标" /></SelectTrigger>
            <SelectContent position="popper">
              {shown.map((t) => (
                <SelectItem key={t.id} value={String(t.id)} disabled={t.nodes.length === 0}>
                  {t.name} · {t.target}{t.nodes.length === 0 ? "（未分配节点）" : `（${t.nodes.length} 台）`}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Picker label="地址族" value={family} onPick={(v) => { setFamily(v); setPicked(null) }} options={[["v4", "IPv4"], ["v6", "IPv6"], ["name", "域名"]]} />
          <Segments<Period> label="时段" options={PERIODS.map((p) => ({ key: p.key, label: p.key === "peak" ? `高峰 ${peakLabel(config)}` : p.label }))} value={period} onPick={setPeriod} />
          <a href="/admin/ping" className="ml-auto text-sm text-muted-foreground underline-offset-2 hover:text-foreground hover:underline">探测设置</a>
        </div>
        {target && view && <TargetNote t={target} w={view.window} interval={view.interval} series={view.series_since} />}
      </Card>

      {error && <Failure message={error} onRetry={retry} stale={!!stale} />}

      <div className="grid grid-cols-2 gap-3 sm:grid-cols-4 xl:grid-cols-7">
        <Stat label="节点数" value={rows.length} />
        <Stat label="数据充足" value={rows.filter((r) => r.v.sufficient).length} />
        <Stat label="表现稳定" value={count("stable")} tone={count("stable") ? "text-emerald-600 dark:text-emerald-400" : ""} />
        <Stat label="延迟波动较大" value={count("volatile")} tone={count("volatile") ? "text-near" : ""} />
        <Stat label="连接失败较多" value={count("failures")} tone={count("failures") ? "text-over" : ""} />
        <Stat label="晚高峰劣化" value={period === "all" ? count("peak") : "—"} tone={count("peak") ? "text-near" : ""} />
        <Stat label="近期质量下降" value={period === "all" ? count("decline") : "—"} tone={count("decline") ? "text-near" : ""} />
      </div>
      {(common.peak.nodes.length > 0 || common.decline.nodes.length > 0) && period === "all" && (
        <p className="rounded-md border border-near/40 bg-near/5 px-3 py-2 text-sm text-near">
          {common.peak.nodes.length > 0 && `${common.peak.nodes.join("、")} 到这个目标在相同日期（${common.peak.dates.join("、")}）都出现了高峰劣化。`}
          {common.decline.nodes.length > 0 && `${common.decline.nodes.join("、")} 到这个目标在相同日期（${common.decline.dates.join("、")}）都比上一期变差。`}
          这只是时间上重合的观测，不能说明原因，也不说明目标本身或某个运营商有问题。
        </p>
      )}

      <Card className="gap-0 p-0">
        <div className="space-y-2 border-b px-4 py-3">
          <Segments
            label="指标"
            options={[
              { key: "all" as const, label: <>全部 <span className="tnum text-xs">{rows.length}</span></> },
              ...(Object.keys(FLAG_LABEL) as Flag[]).filter((f) => count(f) > 0).map((f) => ({ key: f, label: <>{FLAG_LABEL[f]} <span className="tnum text-xs">{count(f)}</span></> })),
            ]}
            value={flag}
            onPick={setFlag}
          />
          <div className="flex flex-wrap items-center gap-2">
            <NodeSearch value={query} onChange={setQuery} className="w-40" placeholder="名称/分组" />
            <Picker label="分组" value={group} onPick={setGroup} options={groupsOf(nodes).map((g) => [g, g])} />
            <Picker label="用途" value={purpose} onPick={setPurpose} options={purposes.map((p) => [p, p])} />
            <Picker label="数据" value={availability} onPick={setAvailability} options={[["enough", "数据充足"], ["short", "数据不足"]]} />
            <Select value={sort} onValueChange={(v) => setSort(v as SortKey)}>
              <SelectTrigger size="sm" aria-label="排序" className="w-auto sm:ml-auto"><SelectValue /></SelectTrigger>
              <SelectContent position="popper">{SORTS.map((s) => <SelectItem key={s.key} value={s.key}>{s.label}</SelectItem>)}</SelectContent>
            </Select>
          </div>
        </div>
        {!view ? (
          <p className="px-5 py-6 text-sm text-muted-foreground">{loading ? "加载中…" : "选择一个探测目标"}</p>
        ) : list.length === 0 ? (
          <p className="px-5 py-6 text-sm text-muted-foreground">没有符合条件的节点</p>
        ) : (
          <>
            <NetTable rows={list} rates={rates} config={config} task={task!} range={range} open={open} onOpen={(id) => setOpen(open === id ? null : id)} />
            <NetCards rows={list} rates={rates} config={config} task={task!} range={range} open={open} onOpen={(id) => setOpen(open === id ? null : id)} />
          </>
        )}
      </Card>
      <p className="text-xs leading-relaxed text-muted-foreground">
        只比较探测同一目标的节点；不同目标之间没有可比性，也不做总排名。延迟是 TCP 握手时间（不含域名解析），失败是 900 ms 内未完成握手或无法解析，不等同于丢包。指标只供参考，不会修改探测、路由或续费意向。
      </p>
      {dialog}
    </div>
  )
}

function Failure({ message, onRetry, stale }: { message: string; onRetry: () => void; stale?: boolean }) {
  return (
    <Card className="flex-row flex-wrap items-center gap-2 p-4 text-sm">
      <CircleAlert className="size-4 text-destructive" />
      <span className="text-destructive">{message}</span>
      {stale && <span className="text-muted-foreground">下面仍是上一次的结果。</span>}
      <Button size="sm" variant="outline" className="ml-auto" onClick={onRetry}><RefreshCw /> 重试</Button>
    </Card>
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

function TargetNote({ t, w, interval, series }: { t: Target; w: NetWindow; interval: number; series: number | null }) {
  return (
    <div className="space-y-1 text-xs leading-relaxed text-muted-foreground">
      <p>
        目标 <span className="font-medium text-foreground">{t.target}</span> · TCP · 每 {interval} 秒一次 · {FAMILY_LABEL[t.family]}
        {t.family === "name" && "：各节点可能解析到不同地址或地址族，不能保证测的是同一台服务器"}
      </p>
      <p>
        {w.resolution === "result"
          ? `按单次探测结果计算（P50、P95、平均值为精确值）。`
          : `按小时汇总计算：失败次数、最小值和最大值精确；P50 为各小时中位数按成功次数加权的中位数（近似）；单次连接的 P95 和平均值不可用。`}
        覆盖率 = 记录到的探测次数 ÷ 按间隔应有的次数。
        {w.beyond_retention && <span className="text-near"> 所选 {w.days} 天超过保留期（{w.resolution === "result" ? "单次结果" : "小时汇总"}只保留 {w.kept_days} 天），覆盖率仍按 {w.days} 天计算。</span>}
      </p>
      {series !== null
        ? <p>当前目标和间隔自 {new Date(series * 1000).toLocaleString("zh-CN", { hour12: false })} 起生效（创建或修改），{series > w.since ? <span className="text-near">之前的记录属于不同的测量，不计入。</span> : "所选范围都在其后。"}</p>
        : <p className="text-near">没有记录到目标或间隔的修改：本版本之前的修改无法追溯，历史数据不能确认都来自同一目标和间隔。</p>}
      <p>节点分配的变化不被记录：未分配期间表现为缺少记录，不算失败。</p>
      {t.changes.at(-1)?.detected && (
        <p className="text-near">目标或间隔在不记录修改的旧版本中改过，修改时间未知；从发现时起重新统计，之前的记录可能混有两个目标，因此不计入。</p>
      )}
    </div>
  )
}

function Flags({ v }: { v: NetAssessment }) {
  return (
    <div className="flex flex-wrap gap-1">
      {v.flags.map((f) => <Badge key={f} variant="outline" className={TONE[f]}>{FLAG_LABEL[f]}</Badge>)}
    </div>
  )
}

function PeakCell({ r }: { r: NodeResult }) {
  const d = r.peak.p50 !== null && r.off.p50 !== null ? r.peak.p50 - r.off.p50 : null
  if (d === null) return <span className="text-muted-foreground">—</span>
  return (
    <span className="tnum">
      {d >= 0 ? "+" : "−"}{ms(Math.abs(d))}
      <span className="block text-xs text-muted-foreground">{r.off.p50 ? `${d >= 0 ? "+" : "−"}${Math.round(Math.abs(d / r.off.p50) * 100)}%` : ""}</span>
    </span>
  )
}

function CostCell({ e, base }: { e: Economics; base: string }) {
  if (e.cost.state === "free") return <>{fmt(0, base)}<span className="block text-xs text-muted-foreground">免费</span></>
  if (e.cost.state === "unknown") return <span className="text-near">未填成本</span>
  if (e.net === null) return <span className="text-near">缺汇率</span>
  return <>{fmt(e.net, base)}</>
}

function NetTable({ rows, rates, config, task, range, open, onOpen }: { rows: Row[]; rates: Rates; config: NetConfig; task: number; range: NetRange; open: number | null; onOpen: (id: number) => void }) {
  const hourly = rows[0]?.s.p50_exact === false
  return (
    <div className="hidden lg:block">
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead className="pl-5">节点</TableHead>
            <TableHead>指标</TableHead>
            <TableHead className="text-right">P50{hourly && "（近似）"}</TableHead>
            <TableHead className="text-right">{hourly ? "小时中位数 P95" : "P95"}</TableHead>
            <TableHead className="text-right">最小 / 最大</TableHead>
            <TableHead className="text-right">失败率</TableHead>
            <TableHead className="text-right">覆盖</TableHead>
            <TableHead className="text-right">高峰 P50 变化</TableHead>
            <TableHead className="pr-5 text-right">月净支出</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {rows.map((x) => {
            const expanded = open === x.n.id
            return (
              <Fragment key={x.n.id}>
                <TableRow className="cursor-pointer" onClick={() => onOpen(x.n.id)} aria-expanded={expanded}>
                  <TableCell className="max-w-48 whitespace-normal pl-5">
                    <div className="flex items-center gap-1.5 font-medium">
                      {expanded ? <ChevronDown className="size-4 shrink-0" /> : <ChevronRight className="size-4 shrink-0" />}
                      {x.asset.important && <Star className="size-3.5 shrink-0 fill-current text-near" aria-label="重要节点" />}
                      <span className="truncate">{x.n.name}</span>
                    </div>
                    <div className="truncate pl-5.5 text-xs text-muted-foreground">{[x.n.group, x.asset.purposes.join("、")].filter(Boolean).join(" · ") || "—"}</div>
                  </TableCell>
                  <TableCell className="max-w-56 whitespace-normal"><Flags v={x.v} /></TableCell>
                  <TableCell className="tnum text-right">{ms(x.s.p50)}</TableCell>
                  <TableCell className="tnum text-right">{ms(x.s.p95 ?? x.s.hourly_p95)}<span className="block text-xs text-muted-foreground">{x.s.spread !== null ? `波动 ${ms(x.s.spread)}` : ""}</span></TableCell>
                  <TableCell className="tnum text-right">{ms(x.s.min)} / {ms(x.s.max)}</TableCell>
                  <TableCell className="tnum text-right">{pct(x.s.fail_rate, 2)}<span className="block text-xs text-muted-foreground">{x.s.failed}/{x.s.attempts}</span></TableCell>
                  <TableCell className={`tnum text-right ${x.v.sufficient ? "" : "text-near"}`}>{pct(x.s.coverage, 0)}</TableCell>
                  <TableCell className="text-right"><PeakCell r={x.r} /></TableCell>
                  <TableCell className="tnum pr-5 text-right"><CostCell e={x.e} base={rates.base} /></TableCell>
                </TableRow>
                {expanded && (
                  <TableRow className="hover:bg-transparent">
                    <TableCell colSpan={9} className="bg-muted/20 p-0 whitespace-normal">
                      <Detail x={x} rates={rates} config={config} task={task} range={range} />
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

function NetCards({ rows, rates, config, task, range, open, onOpen }: { rows: Row[]; rates: Rates; config: NetConfig; task: number; range: NetRange; open: number | null; onOpen: (id: number) => void }) {
  return (
    <ul className="divide-y lg:hidden">
      {rows.map((x) => (
        <li key={x.n.id}>
          <button type="button" onClick={() => onOpen(x.n.id)} aria-expanded={open === x.n.id} className="w-full space-y-2 px-4 py-3 text-left hover:bg-muted/40">
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-1.5 font-medium">
                  {x.asset.important && <Star className="size-3.5 shrink-0 fill-current text-near" aria-label="重要节点" />}
                  <span className="truncate">{x.n.name}</span>
                </div>
                <div className="truncate text-xs text-muted-foreground">{x.n.group || "—"}</div>
              </div>
              <div className="tnum shrink-0 text-right text-sm"><CostCell e={x.e} base={rates.base} /></div>
            </div>
            <Flags v={x.v} />
            <div className="tnum grid grid-cols-4 gap-2 text-xs">
              <div><div className="text-muted-foreground">P50</div>{ms(x.s.p50)}</div>
              <div><div className="text-muted-foreground">{x.s.p50_exact ? "P95" : "小时 P95"}</div>{ms(x.s.p95 ?? x.s.hourly_p95)}</div>
              <div><div className="text-muted-foreground">失败率</div>{pct(x.s.fail_rate, 2)}</div>
              <div><div className="text-muted-foreground">覆盖</div>{pct(x.s.coverage, 0)}</div>
            </div>
          </button>
          {open === x.n.id && <div className="border-t bg-muted/20"><Detail x={x} rates={rates} config={config} task={task} range={range} /></div>}
        </li>
      ))}
    </ul>
  )
}

// ---- one node ----

type HeatData = { attempts: number[][]; p50: (number | null)[][]; spread: (number | null)[][]; fail_rate: (number | null)[][]; approximate: boolean }

function Detail({ x, rates, config, task, range }: { x: Row; rates: Rates; config: NetConfig; task: number; range: NetRange }) {
  const [heat, setHeat] = useState<{ heatmap: HeatData; zone: { name: string; offset: number }; window: NetWindow } | null>(null)
  const [error, setError] = useState("")
  const [attempt, setAttempt] = useState(0)
  useEffect(() => {
    let live = true
    api<{ heatmap: HeatData; zone: { name: string; offset: number }; window: NetWindow }>(`/network/${x.n.id}?task=${task}&range=${range}`).then(
      (d) => { if (live) { setHeat(d); setError("") } },
      (e: Error) => { if (live) setError(e.message) },
    )
    return () => { live = false }
  }, [x.n.id, task, range, attempt])
  const r = x.r
  const slices: [string, NetStats][] = [
    ["全天", r.all],
    [`高峰 ${peakLabel(config)}`, r.peak],
    ["非高峰", r.off],
  ]
  const cmp: [string, NetStats][] = [
    ["本期", r.recent],
    ["上一期", r.previous],
    ["本期高峰", r.recent_peak],
    ["上一期高峰", r.previous_peak],
  ]
  const d = delta(r.recent, r.previous)
  return (
    <div className="space-y-4 px-5 py-4 text-sm">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <ul className="max-w-3xl list-disc space-y-1 pl-4">{x.v.reasons.map((t) => <li key={t}>{t}</li>)}</ul>
        <div className="flex shrink-0 flex-wrap gap-2">
          <a href={`/node/${x.n.id}`} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1 rounded-md border px-2.5 py-1 hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none">
            查看延迟图表 <ExternalLink className="size-3.5" />
          </a>
          <a href="/admin/ping" className="inline-flex items-center rounded-md border px-2.5 py-1 hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none">探测设置</a>
        </div>
      </div>

      <section className="space-y-2">
        <h4 className="font-medium">高峰与非高峰</h4>
        <SliceTable rows={slices} />
      </section>

      <section className="space-y-2">
        <h4 className="font-medium">与上一个同长度时段对比</h4>
        {!r.cmp_available ? (
          <p className="text-xs text-muted-foreground">不可用：上一个时段超出历史保留期，或者目标/间隔在其间修改过。</p>
        ) : (
          <>
            <p className="text-xs text-muted-foreground">
              两段都按{r.cmp_hourly ? "小时汇总（P50 为近似）" : "单次结果"}计算，时长相同，时区相同。
              {r.series_since === null && <span className="text-near">本版本之前目标、间隔或节点分配是否变过无法确认，两期不一定完全可比。</span>}
              P50 {d.p50 === null ? "—" : `${d.p50 >= 0 ? "+" : "−"}${ms(Math.abs(d.p50))}`}，
              {r.cmp_hourly ? "小时中位数 P95" : "P95"} {d.p95 === null ? "—" : `${d.p95 >= 0 ? "+" : "−"}${ms(Math.abs(d.p95))}`}，
              失败率 {d.fail === null ? "—" : `${d.fail >= 0 ? "+" : "−"}${Math.abs(d.fail).toFixed(2)} 个百分点`}。
            </p>
            <SliceTable rows={cmp} />
          </>
        )}
      </section>

      <section className="grid gap-3 sm:grid-cols-2">
        <div className="rounded-lg border bg-background p-3">
          <h4 className="font-medium">资产</h4>
          <dl className="tnum mt-2 space-y-1">
            <Pair k="月成本" v={x.e.cost.state === "free" ? `${fmt(0, rates.base)}（免费）` : x.e.cost.state === "unknown" ? "未填成本" : x.e.costBase === null ? "缺汇率" : fmt(x.e.costBase, rates.base)} />
            <Pair k="月均预期回血" v={x.e.lines.length ? (x.e.recoveryBase === null ? "缺汇率" : fmt(x.e.recoveryBase, rates.base)) : "—"} />
            <Pair k="月净支出" v={x.e.net === null ? "—" : fmt(x.e.net, rates.base)} />
            <Pair k="用途 / 意向" v={`${x.asset.purposes.join("、") || "未分类"} / ${INTENTS.find((i) => i.key === x.asset.intent)!.label}`} />
            {x.asset.important && <Pair k="保护" v="重要节点" />}
          </dl>
          <p className="mt-2 text-xs text-muted-foreground">网络质量只针对这一个目标，不作为取消或续费的依据。</p>
        </div>
        <div className="rounded-lg border bg-background p-3">
          <h4 className="font-medium">数据</h4>
          <dl className="tnum mt-2 space-y-1">
            <Pair k="记录的探测" v={`${r.all.attempts} 次（应有约 ${Math.round(r.all.expected ?? 0)}）`} />
            <Pair k="覆盖率" v={pct(r.all.coverage, 0)} />
            <Pair k="节点在线" v={r.all.slice_minutes ? pct(Math.min(100, (r.all.online_minutes / r.all.slice_minutes) * 100), 0) : "—"} />
            <Pair k="实际记录" v={r.all.first ? `${date(r.all.first)} – ${date(r.all.last)}` : "无记录"} />
            <Pair k="平均延迟" v={r.all.mean === null ? "小时汇总不可用" : ms(r.all.mean)} />
          </dl>
        </div>
      </section>

      <section className="space-y-2">
        <h4 className="font-medium">按星期 × 小时</h4>
        {error ? (
          <p className="flex flex-wrap items-center gap-2 text-xs">
            <span className="text-destructive">{error}</span>
            <Button size="sm" variant="outline" onClick={() => setAttempt(attempt + 1)}><RefreshCw /> 重试</Button>
          </p>
        ) : !heat ? <p className="text-xs text-muted-foreground">加载中…</p> : <NetHeat h={heat.heatmap} zone={heat.zone} w={heat.window} interval={x.r.all.expected && x.r.all.slice_minutes ? (x.r.all.slice_minutes * 60) / x.r.all.expected : 60} />}
      </section>
    </div>
  )
}

function Pair({ k, v }: { k: string; v: React.ReactNode }) {
  return <div className="flex justify-between gap-3"><dt className="min-w-0 text-muted-foreground">{k}</dt><dd className="shrink-0 text-right">{v}</dd></div>
}

function SliceTable({ rows }: { rows: [string, NetStats][] }) {
  return (
    <div className="overflow-x-auto rounded-md border bg-background">
      <table className="tnum w-full min-w-[560px] text-sm whitespace-nowrap">
        <thead className="text-xs text-muted-foreground">
          <tr className="border-b">
            <th className="px-3 py-1.5 text-left font-normal">时段</th>
            <th className="px-3 py-1.5 text-right font-normal">P50</th>
            <th className="px-3 py-1.5 text-right font-normal">P95</th>
            <th className="px-3 py-1.5 text-right font-normal">波动</th>
            <th className="px-3 py-1.5 text-right font-normal" title="比 P50 慢 50 ms 以上且至少一倍的连接">尖峰</th>
            <th className="px-3 py-1.5 text-right font-normal">最大</th>
            <th className="px-3 py-1.5 text-right font-normal">失败率</th>
            <th className="px-3 py-1.5 text-right font-normal">次数</th>
            <th className="px-3 py-1.5 text-right font-normal">覆盖</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([label, s]) => (
            <tr key={label} className="border-b last:border-0">
              <td className="px-3 py-1.5">{label}</td>
              <td className="px-3 py-1.5 text-right">{ms(s.p50)}{s.p50 !== null && !s.p50_exact && <span className="text-xs text-muted-foreground">≈</span>}</td>
              <td className="px-3 py-1.5 text-right">{s.p95 !== null ? ms(s.p95) : s.hourly_p95 !== null ? <span title="小时中位数的 P95，不是单次连接的 P95">{ms(s.hourly_p95)}<span className="text-xs text-muted-foreground">（小时）</span></span> : "—"}</td>
              <td className="px-3 py-1.5 text-right">{ms(s.spread)}</td>
              <td className="px-3 py-1.5 text-right">{s.spikes !== null && s.spikes !== undefined && s.answered > 0 ? pct((s.spikes / s.answered) * 100, 1) : "—"}</td>
              <td className="px-3 py-1.5 text-right">{ms(s.max)}</td>
              <td className="px-3 py-1.5 text-right">{pct(s.fail_rate, 2)}</td>
              <td className="px-3 py-1.5 text-right">{s.attempts}</td>
              <td className="px-3 py-1.5 text-right">{pct(s.coverage, 0)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

type HeatMetric = "p50" | "spread" | "fail_rate"

function NetHeat({ h, zone, w, interval }: { h: HeatData; zone: { name: string; offset: number }; w: NetWindow; interval: number }) {
  const hourly = w.resolution === "hour"
  const [metric, setMetric] = useState<HeatMetric>("p50")
  const values = h[metric]
  const top = Math.max(0, ...values.flat().map((v) => v ?? 0))
  // Failure rates on a fixed 0–10% scale (10% and above darkest); latency and
  // spread relative to this node, since distance sets their level.
  const max = metric === "fail_rate" ? 10 : top
  // Each weekday-hour occurs about days ÷ 7 times; a cell with under half the rounds that implies is thin.
  const thin = ((w.days / 7) * 3_600) / interval * 0.5
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3">
        <Segments<HeatMetric>
          label="热力图指标"
          options={[{ key: "p50", label: "典型延迟" }, ...(hourly ? [] : [{ key: "spread" as const, label: "波动" }]), { key: "fail_rate", label: "失败率" }]}
          value={metric}
          onPick={setMetric}
        />
        <PaletteSelect />
        <span className="text-xs text-muted-foreground">
          时区：{zone.name || "hub 系统时区"}（当前 {offsetLabel(zone.offset)}）
          {w.days < 28 && " · 范围少于 4 周，每格只有一两次观测，不足以说明规律"}
          {h.approximate && " · 时区不是整点偏移，小时汇总按起始时刻计入，属近似"}
        </span>
      </div>
      <HeatGrid
        values={values}
        counts={h.attempts}
        thin={thin}
        max={max || 1}
        format={(v) => (metric === "fail_rate" ? `${v.toFixed(2)}%` : ms(v))}
        countLabel="次探测"
        lowLabel={metric === "fail_rate" ? "0%" : "0 ms"}
        highLabel={metric === "fail_rate" ? "≥ 10%" : `${ms(max)}（本节点最高的格子）`}
        scale={metric === "fail_rate" ? "fixed" : "relative"}
        note={metric === "p50"
          ? hourly ? "每格为该时段各小时中位数的加权中位数（近似）" : "每格为该时段单次结果的中位数"
          : metric === "spread" ? "每格为该时段的 P95 − P50" : "每格为该时段记录的失败 ÷ 记录的探测"}
      />
    </div>
  )
}

// ---- settings ----

function ConfigDialog({ config, onClose, onSaved }: { config: NetConfig; onClose: () => void; onSaved: () => void }) {
  const [c, setC] = useState(config)
  const [busy, setBusy] = useState(false)
  const num = (k: keyof NetConfig, label: string, hint?: string) => (
    <Field label={label} hint={hint}>
      <Input type="number" min="0" step="any" value={String(c[k])} onChange={(e) => setC({ ...c, [k]: Number(e.target.value) || 0 })} />
    </Field>
  )
  async function save() {
    setBusy(true)
    try {
      await api("/network/config", { method: "PUT", body: JSON.stringify(c) })
      toast.success("已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>高峰时段与阈值</DialogTitle>
          <DialogDescription>按 hub 时区（「设置 → 时区」）。开始晚于结束表示跨午夜，例如 22 到 2。</DialogDescription>
        </DialogHeader>
        <div className="space-y-5">
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            {num("peak_start", "高峰开始（点）")}
            {num("peak_end", "高峰结束（点）", "不含该小时")}
          </div>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">数据要求</h3>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {num("min_samples", "最少探测次数")}
              {num("min_coverage", "最低覆盖率 %")}
              {num("min_period_samples", "每个时段最少次数", "高峰、非高峰、前后时段")}
            </div>
          </section>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">指标阈值</h3>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {num("fail_rate", "失败率 ≥ %")}
              {num("fail_min", "且失败至少（次）")}
              {num("spread_ms", "波动 ≥ ms", "P95 − P50")}
              {num("spread_ratio", "且波动 ≥ P50 的 %")}
              {num("degrade_ms", "劣化 ≥ ms", "高峰或近期 P50 增加")}
              {num("degrade_ratio", "且劣化 ≥ %")}
              {num("degrade_fail_pp", "或失败率增加 ≥ 百分点")}
              {num("spike_ms", "尖峰：比 P50 慢 ≥ ms", "且至少慢一倍")}
              {num("spike_share", "尖峰占比 ≥ %")}
              {num("shared_min_nodes", "共同现象最少节点数", "且至少两个相同日期")}
            </div>
          </section>
          <Button type="button" variant="ghost" size="sm" onClick={() => setC(DEFAULT_NET_CONFIG)}>恢复默认</Button>
        </div>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={save} disabled={busy}>{busy ? "保存中…" : "保存"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
