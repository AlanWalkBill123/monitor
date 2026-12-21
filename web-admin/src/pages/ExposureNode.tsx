// Enhanced fork (exposure UX v2): one node of 暴露面监控 in three tabs, current
// observations, the expected baseline and the change history. Grouping,
// sections and suggestions are presentation (lib/exposureGroups.ts); every
// edit goes through the existing baseline route with the revision it was
// chosen against, so a stale page changes nothing.
import { useCallback, useEffect, useMemo, useState } from "react"
import { AlertTriangle, ArrowLeft, Check, ChevronDown, ChevronRight, RefreshCw, Trash2 } from "lucide-react"
import { toast } from "sonner"

import { Command, Segments } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

import { api } from "@/lib/api"
import {
  CLASS, DELIVERY, type BaselineRow, type Detail, edition, endpoint, type EndpointRow, type Hint, KIND, presence, proto, reliable, standing,
  stateOf, type Timeline, type TimelineEntry, address,
} from "@/lib/exposure"
import {
  baselineSection, type Filters, folded, groupBy, type Group, hintOf, missingRequired, NO_FILTER, observed, passes, preview, SECTIONS,
  suggestedNotes, unexpected, type ViewPrefs,
} from "@/lib/exposureGroups"

export const when = (ts: number) =>
  ts ? new Date(ts * 1000).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false }) : "—"

export function StateBadge({ s }: { s: string }) {
  const st = stateOf(s)
  return <Badge variant="outline" className={st.tone} title={st.hint}>{st.label}</Badge>
}

function DeliveryBadge({ d }: { d: string }) {
  const [label, tone] = DELIVERY[d] ?? [d, ""]
  return <Badge variant="outline" className={tone}>{label}</Badge>
}

/** The socket family, as a compact label: what was observed, not what reaches it. */
function FamilyBadge({ label }: { label: string }) {
  return <Badge variant="outline" className="font-normal text-muted-foreground" title="观测到的套接字地址族，不代表实际可达的协议">{label}</Badge>
}

/** A suggestion, said to be one. */
function HintText({ h, note }: { h: Hint | null; note?: string }) {
  if (note) {
    return (
      <span className="text-xs">
        {note}<span className="ml-1 text-muted-foreground">备注</span>
        {h && h.name !== note && <span className="ml-1 text-muted-foreground">· 推测 {h.name}</span>}
      </span>
    )
  }
  if (!h) return <span className="text-xs text-muted-foreground">未识别</span>
  return (
    <span className="text-xs" title="按协议、端口和绑定地址推测，未观测进程；不代表可信">
      {h.name}
      <span className="ml-1 text-muted-foreground">{h.certainty === "candidate" ? "候选" : "推测"}</span>
    </span>
  )
}

const plural = (n: number, unit = "个端点") => `${n} ${unit}`

// Phones: protocol and port, family and status stay in view; scope,
// identification and other secondary columns are hidden below `sm` and
// shown as a line under the endpoint instead.
const WIDE = "hidden sm:table-cell"
const WIDE_COL = "hidden sm:table-column"

function Secondary({ children }: { children: React.ReactNode }) {
  return <div className="mt-0.5 font-sans text-xs text-muted-foreground sm:hidden">{children}</div>
}

/** The endpoint: wraps after the protocol first, and inside a long IPv6 address only when it must. */
function EndpointLabel({ children }: { children: React.ReactNode }) {
  return <span className="min-w-0 wrap-anywhere">{children}</span>
}

// ---- the header ----

function Header({ d }: { d: Detail }) {
  const ok = reliable(d.state)
  const c = d.collector
  const tile = (label: string, value: number | string, tone = "") => (
    <div className="min-w-0">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`text-lg font-medium tabular-nums ${tone}`}>{value}</div>
    </div>
  )
  const attention = d.counts.attention ?? d.counts.unexpected
  const counted = ok || d.state === "partial"
  const missing = missingRequired(d.baseline, d.state).length
  return (
    <Card className="gap-3 p-4">
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <StateBadge s={d.state} />
        <span className="text-xs text-muted-foreground">{stateOf(d.state).hint}</span>
      </div>
      <div className="flex flex-wrap gap-x-6 gap-y-1 text-xs text-muted-foreground">
        <span>系统：{d.node.os || "—"}</span>
        <span>Agent：{edition({ edition: c.edition, os: d.node.os, agent_version: d.node.agent_version })} {d.node.agent_version}</span>
        <span>最后采集：{when(c.at)}{c.status && c.status !== "ok" ? `（${stateOf(c.status === "unsupported" ? "collector_unsupported" : c.status).label}）` : ""}</span>
      </div>
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
        {tile("当前观测", c.received ? d.counts.current : "—")}
        {tile("非预期", counted ? attention : "—", counted && attention ? "text-destructive" : "")}
        {tile("预期基线", d.counts.baseline)}
        {tile("必需缺失", ok ? missing : "—", ok && missing ? "text-destructive" : "")}
      </div>
      <details className="text-xs text-muted-foreground">
        <summary className="cursor-pointer select-none">采集诊断</summary>
        <div className="mt-2 grid gap-x-6 gap-y-1 sm:grid-cols-2">
          <span>内核：{d.node.kernel || "—"}</span>
          <span>采集：第 {c.seq || 0} 次（本次运行）· 收到 {when(c.received)}</span>
          <span>计入确认的独立采集：{c.collections}</span>
          <span>范围：{c.scope || "未知"} · 自检：{c.check === "ok" ? "通过（看到自身连接）" : c.check === "failed" ? "失败" : "不适用"}</span>
          <span>来源：{c.sources.map(([n, s]) => `${n} ${s}`).join("，") || "—"}</span>
          <span>读取 {c.rows} 行，用时 {(c.cost_us / 1000).toFixed(1)} ms{c.truncated ? "，已截断" : ""}</span>
          <span>临时端口范围：{c.eph[0]}–{c.eph[1]}</span>
          <span>确认规则：新端点 2 次独立采集，临时范围 UDP 4 次；消失需连续 2 次完整采集</span>
        </div>
        {c.reason && <p className="mt-1 text-near">节点说明：{c.reason}</p>}
      </details>
    </Card>
  )
}

/** How a node's administrator switches collection on; never a remote action. */
function EnableHelp({ windows }: { windows: boolean }) {
  return (
    <Card className="gap-2 p-4 text-xs text-muted-foreground">
      <p className="text-foreground">在该节点本机开启采集（需要节点管理员权限）：</p>
      {windows ? (
        <Command>{"& \"$env:ProgramFiles\\Monitor Agent\\monitor-agent.exe\" install --exposure on"}</Command>
      ) : (
        <Command>sudo sh /opt/monitor/custom/current/install-custom.sh --exposure on</Command>
      )}
      <p>关闭时把 on 换成 off。关闭后已有记录保留，不会被当作端口关闭。</p>
    </Card>
  )
}

// ---- batch preview ----

type Batch = {
  title: string; action: string; keys: string[]; body: (overwrite: boolean) => object; done: string
  /** Notes are offered: whether to overwrite existing ones. */
  notes?: boolean; extra?: string
}

function BatchDialog({ batch, d, busy, onClose, onConfirm }: {
  batch: Batch; d: Detail; busy: boolean; onClose: () => void; onConfirm: (body: object) => void
}) {
  const [overwrite, setOverwrite] = useState(false)
  const p = preview(batch.keys, d.baseline)
  const body = batch.body(overwrite) as { notes?: Record<string, string> }
  const noteCount = body.notes ? Object.keys(body.notes).length : 0
  const keys = batch.notes ? Object.keys(body.notes ?? {}) : batch.keys
  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>{batch.title}</DialogTitle>
          <DialogDescription className="leading-relaxed">
            将{batch.action} {plural(batch.notes ? noteCount : p.count, "个原始端点")}
            {p.required > 0 && <span className="text-destructive">，其中 {p.required} 个标为必需</span>}。
            全部成功或全部不改：页面打开后基线如有变化，本次不会应用。
          </DialogDescription>
        </DialogHeader>
        {batch.extra && <p className="text-xs text-muted-foreground">{batch.extra}</p>}
        {batch.notes && (
          <label className="flex items-center gap-2 text-sm">
            <input type="checkbox" checked={overwrite} onChange={() => setOverwrite(!overwrite)} />
            也覆盖已有的备注（默认只填空白备注）
          </label>
        )}
        <ul className="max-h-60 space-y-0.5 overflow-y-auto rounded-md border p-2 font-mono text-xs">
          {keys.slice(0, 200).map((k) => {
            const [pr, a, port] = k.split("|")
            const b = d.baseline.find((x) => x.key === k)
            return (
              <li key={k} className="flex flex-wrap gap-x-2">
                <span>{proto(pr)} {address(a)}:{port}</span>
                {b?.required && <span className="font-sans text-destructive">必需</span>}
                {batch.notes && body.notes?.[k] && <span className="font-sans text-muted-foreground">→ {body.notes[k]}{b?.note ? `（原：${b.note}）` : ""}</span>}
              </li>
            )
          })}
          {keys.length > 200 && <li className="font-sans text-muted-foreground">……另有 {keys.length - 200} 个</li>}
          {keys.length === 0 && <li className="font-sans text-muted-foreground">没有需要更改的端点</li>}
        </ul>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={() => onConfirm(body)} disabled={busy || keys.length === 0}>确认{batch.action}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

// ---- shared pieces ----

function Picker({ label, value, options, onPick }: { label: string; value: string; options: [string, string][]; onPick: (v: string) => void }) {
  return (
    <Select value={value} onValueChange={onPick}>
      <SelectTrigger size="sm" aria-label={label} className="w-auto min-w-24"><SelectValue /></SelectTrigger>
      <SelectContent position="popper">
        <SelectItem value="all">全部{label}</SelectItem>
        {options.map(([k, l]) => <SelectItem key={k} value={k}>{l}</SelectItem>)}
      </SelectContent>
    </Select>
  )
}

function Tick({ keys, picked, onPick, label }: { keys: string[]; picked: Set<string>; onPick: (keys: string[], on: boolean) => void; label: string }) {
  if (keys.length === 0) return <span className="inline-block w-4" />
  const all = keys.every((k) => picked.has(k))
  const some = keys.some((k) => picked.has(k))
  return (
    <input type="checkbox" aria-label={label} checked={all} ref={(el) => { if (el) el.indeterminate = some && !all }}
      onChange={() => onPick(keys, !all)} />
  )
}

function usePicked() {
  const [picked, setPicked] = useState<Set<string>>(new Set())
  const onPick = useCallback((keys: string[], on: boolean) => {
    setPicked((p) => {
      const n = new Set(p)
      for (const k of keys) {
        if (on) n.add(k)
        else n.delete(k)
      }
      return n
    })
  }, [])
  return { picked, onPick, clear: () => setPicked(new Set()) }
}

function Section({ title, hint, count, tone = "", open, onToggle, action, children }: {
  title: string; hint: string; count: React.ReactNode; tone?: string; open: boolean; onToggle: () => void; action?: React.ReactNode; children: React.ReactNode
}) {
  return (
    <div className="rounded-md border">
      <div className="flex flex-wrap items-center gap-2 px-3 py-2">
        <button className="flex min-w-0 items-center gap-1.5 text-left text-sm font-medium" aria-expanded={open} onClick={onToggle}>
          {open ? <ChevronDown className="size-4 shrink-0" /> : <ChevronRight className="size-4 shrink-0" />}
          <span className={tone}>{title}</span>
          <span className="text-xs font-normal text-muted-foreground tabular-nums">{count}</span>
        </button>
        <span className="hidden min-w-0 flex-1 truncate text-xs text-muted-foreground sm:block" title={hint}>{hint}</span>
        {action}
      </div>
      {open && <div className="overflow-x-auto border-t">{children}</div>}
    </div>
  )
}

// ---- current observations ----

function groupStatus(g: Group<EndpointRow>): { label: string; tone: string } {
  const odd = g.members.filter(unexpected)
  if (odd.length) {
    const fams = [...new Set(odd.map((m) => (m.family === "ipv6" ? "IPv6" : "IPv4")))].join("、")
    return { label: g.members.length > 1 ? `${odd.length}/${g.members.length} 非基线（${fams}）` : "非基线", tone: "text-destructive" }
  }
  if (g.members.length === 1) return standing(g.members[0])
  const expected = g.members.filter((m) => m.expected).length
  if (expected === g.members.length) {
    const req = g.members.filter((m) => m.required).length
    return { label: req ? `基线内 · 必需 ${req}/${g.members.length}` : "基线内", tone: "text-muted-foreground" }
  }
  return { label: `${expected}/${g.members.length} 在基线中`, tone: "text-near" }
}

function ObservedGroupRow({ g, notes, prefs, picked, onPick }: {
  g: Group<EndpointRow>; notes: Map<string, string>; prefs: ViewPrefs; picked: Set<string>; onPick: (keys: string[], on: boolean) => void
}) {
  const [open, setOpen] = useState(false)
  const candidates = g.members.filter((m) => !m.expected).map((m) => m.key)
  const s = groupStatus(g)
  const single = g.members.length === 1 ? g.members[0] : null
  const note = single ? notes.get(single.key) : g.members.map((m) => notes.get(m.key)).find(Boolean)
  return (
    <>
      <tr className="border-b last:border-0">
        <td className="w-8 py-1.5 pl-3"><Tick keys={candidates} picked={picked} onPick={onPick} label={`选择 ${proto(g.proto)} ${g.port}`} /></td>
        <td className="py-1.5">
          <button className="flex items-center gap-1 text-left font-mono text-xs" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? <ChevronDown className="size-3.5 shrink-0" /> : <ChevronRight className="size-3.5 shrink-0" />}
            <EndpointLabel>{single ? endpoint(single) : `${proto(g.proto)} ${g.port}`}</EndpointLabel>
            {!single && <span className="hidden shrink-0 font-sans text-muted-foreground sm:inline">（{g.members.length} 个地址）</span>}
          </button>
          <Secondary>{!single && `${g.members.length} 个地址 · `}{CLASS[g.class] ?? g.class} · <HintText h={hintOf(g.hint, prefs)} note={note} /></Secondary>
        </td>
        <td className="py-1.5"><FamilyBadge label={g.family} /></td>
        <td className={`py-1.5 text-xs ${WIDE}`}>{CLASS[g.class] ?? g.class}</td>
        <td className={`py-1.5 ${WIDE}`}><HintText h={hintOf(g.hint, prefs)} note={note} /></td>
        <td className={`py-1.5 pr-3 text-xs ${s.tone}`}>{s.label}</td>
      </tr>
      {open && g.members.map((m) => {
        const ms = standing(m)
        return (
          <tr key={m.key} className="border-b bg-muted/30 text-xs last:border-0">
            <td className="py-1 pl-3">{!m.expected && <input type="checkbox" aria-label={`选择 ${endpoint(m)}`} checked={picked.has(m.key)} onChange={() => onPick([m.key], !picked.has(m.key))} />}</td>
            <td className="py-1 pl-5 font-mono">
              <EndpointLabel>{endpoint(m)}</EndpointLabel>
              <Secondary>{CLASS[m.class] ?? m.class} · {m.confirmed ? "已确认" : `待确认 ${m.streak}/${m.need}`} · 套接字 {m.sockets}{m.eph ? " · 临时端口范围" : ""}</Secondary>
            </td>
            <td className="py-1">{m.family === "ipv6" ? "IPv6" : "IPv4"}</td>
            <td className={`py-1 ${WIDE}`}>{CLASS[m.class] ?? m.class}</td>
            <td className={`py-1 text-muted-foreground ${WIDE}`}>
              {m.confirmed ? "已确认" : `待确认 ${m.streak}/${m.need}`} · 套接字 {m.sockets}{m.eph ? " · 临时端口范围" : ""}
              {m.required && <span className="ml-1 text-foreground">· 必需</span>}
            </td>
            <td className={`py-1 pr-3 ${ms.tone}`}>{ms.label}{m.required && <span className="text-foreground sm:hidden"> · 必需</span>}</td>
          </tr>
        )
      })}
    </>
  )
}

const SELECTABLE_SECTIONS = new Set(["os", "link_local", "loopback"])

function Observations({ d, prefs, onEdit }: { d: Detail; prefs: ViewPrefs; onEdit: (body: object, done: string) => Promise<boolean> }) {
  const [f, setF] = useState<Filters>(NO_FILTER)
  const [raw, setRaw] = useState(false)
  const [open, setOpen] = useState<Record<string, boolean>>({})
  const [batch, setBatch] = useState<Batch | null>(null)
  const [busy, setBusy] = useState(false)
  const { picked, onPick, clear } = usePicked()
  const rows = useMemo(() => d.endpoints.filter((e) => passes(e, f, prefs)), [d.endpoints, f, prefs])
  const by = useMemo(() => observed(rows, prefs), [rows, prefs])
  const notes = useMemo(() => new Map(d.baseline.filter((b) => b.note).map((b) => [b.key, b.note])), [d.baseline])
  const isOpen = (s: string) => open[s] ?? !folded(s as never, prefs)
  const accept = () => {
    const keys = [...picked].filter((k) => d.endpoints.some((e) => e.key === k && !e.expected))
    const hints = Object.fromEntries(d.endpoints.filter((e) => keys.includes(e.key) && e.service).map((e) => [e.key, e.service!.name]))
    const withNotes = prefs.suggest_notes && Object.keys(hints).length > 0
    setBatch({
      title: "接受为预期", action: "接受", keys, done: `已接受 ${keys.length} 个端点为预期`,
      body: () => ({ add: keys, ...(withNotes ? { notes: hints } : {}) }),
      extra: withNotes ? `已识别的 ${Object.keys(hints).length} 个会以推荐名称作为备注（新加入基线，原本没有备注）。推荐名称只是按端口推测。` : undefined,
    })
  }
  const shown = rows.length
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        <Picker label="协议" value={f.proto} options={[["t", "TCP"], ["u", "UDP"]]} onPick={(v) => setF({ ...f, proto: v })} />
        <Picker label="地址族" value={f.family} options={[["ipv4", "IPv4"], ["ipv6", "IPv6"]]} onPick={(v) => setF({ ...f, family: v })} />
        <Picker label="绑定范围" value={f.scope} options={Object.entries(CLASS)} onPick={(v) => setF({ ...f, scope: v })} />
        <Picker label="识别" value={f.ident} options={[["known", "已识别"], ["unknown", "未识别"]]} onPick={(v) => setF({ ...f, ident: v })} />
        <Picker label="基线状态" value={f.baseline} options={[["expected", "基线内"], ["unexpected", "不在基线"]]} onPick={(v) => setF({ ...f, baseline: v })} />
        <label className="flex items-center gap-1.5 text-xs">
          <input type="checkbox" checked={raw} onChange={() => setRaw(!raw)} /> 全部原始端点
        </label>
        <div className="ml-auto flex items-center gap-2">
          {picked.size > 0 && <Button size="sm" variant="ghost" onClick={clear}>清除选择</Button>}
          <Button size="sm" disabled={!picked.size} onClick={accept}><Check /> 接受所选为预期（{picked.size}）</Button>
        </div>
      </div>
      {!reliable(d.state) && d.endpoints.length > 0 && (
        <p className="text-xs text-near">这是最后一次收到的结果（{stateOf(d.state).label}）；未列出的端点状态未知。</p>
      )}
      {d.endpoints.length === 0 ? (
        <p className="text-xs text-muted-foreground">{reliable(d.state) ? "最近一次完整采集没有监听端点。" : d.collector.received ? "没有可用的采集结果。" : "尚未收到采集结果。"}</p>
      ) : shown === 0 ? (
        <p className="text-xs text-muted-foreground">没有符合筛选条件的端点。</p>
      ) : raw ? (
        <RawTable rows={rows} prefs={prefs} notes={notes} picked={picked} onPick={onPick} />
      ) : (
        SECTIONS.map((s) => {
          const groups = by.get(s.id)!
          if (!groups.length) return null
          const total = groups.reduce((n, g) => n + g.members.length, 0)
          // 需要关注 counts the unexpected endpoints, as the header does; merged
          // rows may also hold expected siblings, said apart.
          const odd = groups.reduce((n, g) => n + g.anomalies, 0)
          const count = s.id === "attention" && odd !== total ? `${odd} 个非基线（行内共 ${total} 个端点）` : total
          const selectable = groups.flatMap((g) => g.members.filter((m) => !m.expected).map((m) => m.key))
          return (
            <Section key={s.id} title={s.title} hint={s.hint} count={count} tone={s.id === "attention" ? "text-destructive" : ""}
              open={isOpen(s.id)} onToggle={() => setOpen({ ...open, [s.id]: !isOpen(s.id) })}
              action={SELECTABLE_SECTIONS.has(s.id) && selectable.length > 0 && (
                <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => onPick(selectable, true)}>选中本组非基线（{selectable.length}）</Button>
              )}>
              <table className="w-full table-fixed text-sm sm:min-w-[640px]">
                <colgroup><col className="w-7 sm:w-8" /><col className="sm:w-[30%]" /><col className="w-[5.5rem] sm:w-[12%]" /><col className={`w-[12%] ${WIDE_COL}`} /><col className={`w-[24%] ${WIDE_COL}`} /><col className="w-[5.5rem] sm:w-auto" /></colgroup>
                <tbody>
                  {groups.map((g) => <ObservedGroupRow key={g.id} g={g} notes={notes} prefs={prefs} picked={picked} onPick={onPick} />)}
                </tbody>
              </table>
            </Section>
          )
        })
      )}
      <p className="text-xs text-muted-foreground">
        非基线端点不会自动进入基线，未知端点也不会被自动信任。服务名称按端口推测，未观测进程；IPv4 / IPv6 是观测到的套接字地址族，不代表实际可达的协议。
      </p>
      {batch && (
        <BatchDialog batch={batch} d={d} busy={busy} onClose={() => setBatch(null)} onConfirm={async (body) => {
          setBusy(true)
          const ok = await onEdit(body, batch.done)
          setBusy(false)
          if (ok) { setBatch(null); clear() }
        }} />
      )}
    </div>
  )
}

function RawTable({ rows, prefs, notes, picked, onPick }: {
  rows: EndpointRow[]; prefs: ViewPrefs; notes: Map<string, string>; picked: Set<string>; onPick: (keys: string[], on: boolean) => void
}) {
  return (
    <div className="overflow-x-auto rounded-md border">
      <table className="w-full text-sm sm:min-w-[680px]">
        <thead className="text-left text-xs text-muted-foreground">
          <tr className="border-b">
            <th className="w-8 py-1.5 pl-3" /><th className="py-1.5 font-normal">端点</th><th className="py-1.5 font-normal">地址族</th>
            <th className={`py-1.5 font-normal ${WIDE}`}>绑定范围</th><th className={`py-1.5 font-normal ${WIDE}`}>识别</th><th className="py-1.5 pr-3 font-normal sm:pr-0">状态</th>
            <th className={`py-1.5 pr-3 text-right font-normal ${WIDE}`}>套接字</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((e) => {
            const s = standing(e)
            return (
              <tr key={e.key} className="border-b last:border-0">
                <td className="py-1.5 pl-3">{!e.expected && <input type="checkbox" aria-label={`选择 ${endpoint(e)}`} checked={picked.has(e.key)} onChange={() => onPick([e.key], !picked.has(e.key))} />}</td>
                <td className="py-1.5 font-mono text-xs">
                  <EndpointLabel>{endpoint(e)}</EndpointLabel>
                  <Secondary>{CLASS[e.class] ?? e.class} · <HintText h={hintOf(e.service, prefs)} note={notes.get(e.key)} /> · 套接字 {e.sockets}</Secondary>
                </td>
                <td className="py-1.5 text-xs">{e.family === "ipv6" ? "IPv6" : "IPv4"}</td>
                <td className={`py-1.5 text-xs ${WIDE}`}>{CLASS[e.class] ?? e.class}</td>
                <td className={`py-1.5 ${WIDE}`}><HintText h={hintOf(e.service, prefs)} note={notes.get(e.key)} /></td>
                <td className={`py-1.5 pr-3 text-xs sm:pr-0 ${s.tone}`}>{s.label}{e.required ? " · 必需" : ""}</td>
                <td className={`py-1.5 pr-3 text-right text-xs tabular-nums ${WIDE}`}>{e.sockets}</td>
              </tr>
            )
          })}
        </tbody>
      </table>
    </div>
  )
}

// ---- the expected baseline ----

/** A baseline note: a draft only while typing, otherwise the stored note; saved on blur. */
function useNote(b: BaselineRow, onEdit: (body: object, done: string) => Promise<boolean>) {
  const [draft, setDraft] = useState<string | null>(null)
  return (className: string) => (
    <Input className={`h-7 text-xs ${className}`} maxLength={60} value={draft ?? b.note} placeholder={b.service?.name ?? "备注"} aria-label={`备注 ${endpoint(b)}`}
      onChange={(e) => setDraft(e.target.value)}
      onBlur={() => {
        if (draft !== null && draft !== b.note) onEdit({ notes: { [b.key]: draft } }, "备注已保存").then(() => setDraft(null))
        else setDraft(null)
      }} />
  )
}

function RequiredBox({ b, onEdit }: { b: BaselineRow; onEdit: (body: object, done: string) => Promise<boolean> }) {
  return (
    <label className="flex items-center gap-1">
      <input type="checkbox" aria-label={`必需 ${endpoint(b)}`} checked={b.required}
        onChange={() => onEdit({ required: { [b.key]: !b.required } }, b.required ? "已取消必需" : "已标为必需")} />必需
    </label>
  )
}

function RemoveButton({ b, onEdit }: { b: BaselineRow; onEdit: (body: object, done: string) => Promise<boolean> }) {
  return <Button size="icon" variant="ghost" className="size-7" aria-label={`移出基线 ${endpoint(b)}`} onClick={() => onEdit({ remove: [b.key] }, "已移出基线")}><Trash2 /></Button>
}

/** A group member on a wide screen: its own row of controls under the group. */
function BaselineMember({ b, d, onEdit }: { b: BaselineRow; d: Detail; onEdit: (body: object, done: string) => Promise<boolean> }) {
  const note = useNote(b, onEdit)
  const p = presence(b, d.state)
  return (
    <tr className="border-b bg-muted/30 text-xs last:border-0">
      <td className="py-1 pl-3" />
      <td className="py-1 pl-5 font-mono">{endpoint(b)}</td>
      <td className="py-1">{b.family === "ipv6" ? "IPv6" : "IPv4"}</td>
      <td className={`py-1 ${p.tone}`}>{p.label}</td>
      <td className="py-1"><RequiredBox b={b} onEdit={onEdit} /></td>
      <td className="py-1">{note("w-36")}</td>
      <td className="py-1 text-muted-foreground">{b.by === "initial" ? "初始采集" : "管理员"} · {when(b.since)}</td>
      <td className="py-1 pr-3"><RemoveButton b={b} onEdit={onEdit} /></td>
    </tr>
  )
}

/** A group member on a phone: a row in the group's own columns, controls stacked. */
function BaselineMemberCompact({ b, d, onEdit }: { b: BaselineRow; d: Detail; onEdit: (body: object, done: string) => Promise<boolean> }) {
  const note = useNote(b, onEdit)
  const p = presence(b, d.state)
  return (
    <tr className="border-b bg-muted/30 text-xs last:border-0 sm:hidden">
      <td className="py-1 pl-3" />
      <td className="py-1 pl-4 font-mono">
        <EndpointLabel>{endpoint(b)}</EndpointLabel>
        <Secondary>
          {note("mt-1 w-full")}
          <span className="mt-0.5 block">{b.by === "initial" ? "初始采集" : "管理员"} · {when(b.since)}</span>
        </Secondary>
      </td>
      <td className="py-1">{b.family === "ipv6" ? "IPv6" : "IPv4"}</td>
      <td className={WIDE} /><td className={WIDE} />
      <td className="py-1 pr-3 align-top">
        <span className={p.tone}>{p.label}</span>
        <div className="mt-1 flex items-center gap-1"><RequiredBox b={b} onEdit={onEdit} /><RemoveButton b={b} onEdit={onEdit} /></div>
      </td>
      <td className={WIDE} />
    </tr>
  )
}

function BaselineGroupRow({ g, d, prefs, picked, onPick, onEdit }: {
  g: Group<BaselineRow>; d: Detail; prefs: ViewPrefs; picked: Set<string>; onPick: (keys: string[], on: boolean) => void
  onEdit: (body: object, done: string) => Promise<boolean>
}) {
  const [open, setOpen] = useState(false)
  const single = g.members.length === 1 ? g.members[0] : null
  const req = g.members.filter((m) => m.required).length
  const states = g.members.map((m) => presence(m, d.state))
  const worst = states.find((s) => s.tone.includes("destructive")) ?? states.find((s) => s.tone.includes("near")) ?? states[0]
  const notes = [...new Set(g.members.map((m) => m.note).filter(Boolean))]
  return (
    <>
      <tr className="border-b last:border-0">
        <td className="w-8 py-1.5 pl-3"><Tick keys={g.members.map((m) => m.key)} picked={picked} onPick={onPick} label={`选择 ${proto(g.proto)} ${g.port}`} /></td>
        <td className="py-1.5">
          <button className="flex items-center gap-1 text-left font-mono text-xs" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? <ChevronDown className="size-3.5 shrink-0" /> : <ChevronRight className="size-3.5 shrink-0" />}
            <EndpointLabel>{single ? endpoint(single) : `${proto(g.proto)} ${g.port}`}</EndpointLabel>
            {!single && <span className="hidden shrink-0 font-sans text-muted-foreground sm:inline">（{g.members.length} 个地址）</span>}
          </button>
          <Secondary>{!single && `${g.members.length} 个地址 · `}{CLASS[g.class] ?? g.class} · <HintText h={hintOf(g.hint, prefs)} note={notes.join("、")} /></Secondary>
        </td>
        <td className="py-1.5"><FamilyBadge label={g.family} /></td>
        <td className={`py-1.5 text-xs ${WIDE}`}>{CLASS[g.class] ?? g.class}</td>
        <td className={`py-1.5 ${WIDE}`}><HintText h={hintOf(g.hint, prefs)} note={notes.join("、")} /></td>
        <td className={`py-1.5 pr-3 text-xs sm:pr-0 ${worst.tone}`}>
          {g.members.length > 1 && new Set(states.map((s) => s.label)).size > 1 ? `${worst.label}（部分）` : worst.label}
          {req > 0 && <span className="block text-foreground sm:hidden">必需{g.members.length > 1 ? ` ${req}/${g.members.length}` : ""}</span>}
        </td>
        <td className={`py-1.5 pr-3 text-xs ${WIDE}`}>{req ? <span className="text-foreground">必需{g.members.length > 1 ? ` ${req}/${g.members.length}` : ""}</span> : <span className="text-muted-foreground">—</span>}</td>
      </tr>
      {open && (
        <tr className="hidden border-b last:border-0 sm:table-row">
          <td colSpan={7} className="p-0">
            <table className="w-full text-sm"><tbody>{g.members.map((m) => <BaselineMember key={m.key} b={m} d={d} onEdit={onEdit} />)}</tbody></table>
          </td>
        </tr>
      )}
      {open && g.members.map((m) => <BaselineMemberCompact key={m.key} b={m} d={d} onEdit={onEdit} />)}
    </>
  )
}

function Baseline({ d, prefs, onEdit }: { d: Detail; prefs: ViewPrefs; onEdit: (body: object, done: string) => Promise<boolean> }) {
  const { picked, onPick, clear } = usePicked()
  const [batch, setBatch] = useState<Batch | null>(null)
  const [busy, setBusy] = useState(false)
  const [open, setOpen] = useState<Record<string, boolean>>({})
  const sections = useMemo(() => {
    const by = { missing_required: [] as BaselineRow[], present: [] as BaselineRow[], absent: [] as BaselineRow[] }
    for (const b of d.baseline) by[baselineSection(b, d.state)].push(b)
    return by
  }, [d.baseline, d.state])
  const keys = [...picked].filter((k) => d.baseline.some((b) => b.key === k))
  const rows = d.baseline.filter((b) => picked.has(b.key))
  const run = (b: Batch) => setBatch(b)
  const selectWhere = (f: (b: BaselineRow) => boolean) => onPick(d.baseline.filter(f).map((b) => b.key), true)
  const isOpen = (s: string, dflt: boolean) => open[s] ?? dflt
  const block = (id: keyof typeof sections, title: string, hint: string, dflt: boolean, tone = "") => {
    const list = sections[id]
    if (!list.length) return null
    return (
      <Section title={title} hint={hint} count={list.length} tone={tone} open={isOpen(id, dflt)} onToggle={() => setOpen({ ...open, [id]: !isOpen(id, dflt) })}>
        <table className="w-full table-fixed text-sm sm:min-w-[680px]">
          <colgroup><col className="w-7 sm:w-8" /><col className="sm:w-[28%]" /><col className="w-[5.5rem] sm:w-[12%]" /><col className={`w-[11%] ${WIDE_COL}`} /><col className={`w-[24%] ${WIDE_COL}`} /><col className="w-[5.5rem] sm:w-auto" /><col className={`w-20 ${WIDE_COL}`} /></colgroup>
          <tbody>{groupBy(list, prefs).map((g) => <BaselineGroupRow key={g.id} g={g} d={d} prefs={prefs} picked={picked} onPick={onPick} onEdit={onEdit} />)}</tbody>
        </table>
      </Section>
    )
  }
  const reviewing = d.collector.initialized && !d.reviewed
  return (
    <div className="space-y-3">
      {reviewing && (
        <Card className="flex-row flex-wrap items-center gap-2 border-near/40 p-3 text-xs">
          <Badge variant="outline" className="text-near border-near/40">初始基线待审核</Badge>
          <span className="min-w-0 flex-1 text-muted-foreground">首次完整采集看到的端点已记为初始基线，没有发通知。移除不该有的、标出必需的，确认后再标记已审核；审核只能由你标记。</span>
          <Button size="sm" variant="outline" onClick={() => onEdit({ reviewed: true }, "已标记为已审核")}>标记已审核</Button>
        </Card>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-xs text-muted-foreground">选择：</span>
        <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => selectWhere(() => true)}>全部</Button>
        <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => selectWhere((b) => b.service?.group === "os")}>推测为系统服务</Button>
        <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => selectWhere((b) => b.class === "loopback")}>仅本机</Button>
        <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={() => selectWhere((b) => baselineSection(b, d.state) === "absent")}>当前未监听（非必需）</Button>
        {picked.size > 0 && <Button size="sm" variant="ghost" className="h-7 text-xs" onClick={clear}>清除（{keys.length}）</Button>}
        <div className="ml-auto flex flex-wrap gap-2">
          <Button size="sm" variant="outline" disabled={!keys.length} onClick={() => run({ title: "标为必需", action: "标为必需", keys, done: "已标为必需", body: () => ({ required: Object.fromEntries(keys.map((k) => [k, true])) }), extra: "必需端点消失会单独显示；只有在通知设置中开启「必需端点消失」才会发通知。" })}>标为必需</Button>
          <Button size="sm" variant="outline" disabled={!keys.length} onClick={() => run({ title: "取消必需", action: "取消必需", keys, done: "已取消必需", body: () => ({ required: Object.fromEntries(keys.map((k) => [k, false])) }) })}>取消必需</Button>
          {prefs.suggest_notes && (
            <Button size="sm" variant="outline" disabled={!keys.length} onClick={() => run({ title: "应用推荐备注", action: "写入备注", keys, notes: true, done: "推荐备注已写入", body: (overwrite) => ({ notes: suggestedNotes(rows, overwrite) }), extra: "推荐名称只是按端口推测；没有推荐的端点不会改动。" })}>应用推荐备注</Button>
          )}
          <Button size="sm" variant="outline" className="text-destructive" disabled={!keys.length} onClick={() => run({ title: "移出基线", action: "移出基线", keys, done: `已移出 ${keys.length} 个端点`, body: () => ({ remove: keys }), extra: "移出后，若这些端点仍在监听，会作为非基线端点显示并按通知设置提醒。" })}><Trash2 /> 移出基线</Button>
        </div>
      </div>
      {d.baseline.length === 0 ? (
        <p className="text-xs text-muted-foreground">还没有基线：收到第一次完整采集后自动生成，供审核。</p>
      ) : (
        <>
          {block("missing_required", "必需端点缺失", "标为必需、最近一次完整采集没有看到", true, "text-destructive")}
          {block("present", reliable(d.state) ? "在监听" : "基线端点（当前状态未知）", reliable(d.state) ? "最近一次完整采集看到" : "采集不完整或不可用：不据此判断缺失", true)}
          {block("absent", "当前未监听（非必需）", "最近一次完整采集没有看到；不是必需端点", !prefs.collapse_absent)}
        </>
      )}
      {batch && (
        <BatchDialog batch={batch} d={d} busy={busy} onClose={() => setBatch(null)} onConfirm={async (body) => {
          setBusy(true)
          const ok = await onEdit(body, batch.done)
          setBusy(false)
          if (ok) { setBatch(null); clear() }
        }} />
      )}
    </div>
  )
}

// ---- change history ----

function TimelineRow({ e }: { e: TimelineEntry }) {
  const [open, setOpen] = useState(false)
  if (e.type === "event") {
    return (
      <li className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 py-1 text-sm">
        <span className="w-24 shrink-0 text-xs text-muted-foreground tabular-nums">{when(e.change.at)}</span>
        <Badge variant="outline" className="text-xs">{KIND[e.change.kind] ?? e.change.kind}</Badge>
        <span className="order-last min-w-0 basis-full break-words sm:order-none sm:basis-auto sm:flex-1">{e.text}</span>
        <DeliveryBadge d={e.change.delivery} />
      </li>
    )
  }
  const head = e.type === "churn"
    ? <>反复变化 <span className="font-mono text-xs">{proto(e.proto)} {address(e.addr)}:{e.port}</span>（{CLASS[e.class] ?? e.class}）：出现 {e.appeared} 次、消失 {e.disappeared} 次，{when(e.first)} 至 {when(e.last)}</>
    : <>批量{KIND[e.kind] ?? e.kind} {e.count} 个端点</>
  return (
    <li className="py-1 text-sm">
      <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5">
        <span className="w-24 shrink-0 text-xs text-muted-foreground tabular-nums">{when(e.type === "churn" ? e.last : e.at)}</span>
        <Badge variant="outline" className="text-xs">{e.type === "churn" ? `已聚合 ${e.count} 条` : "批量操作"}</Badge>
        <button className="order-last flex min-w-0 basis-full items-baseline gap-1 text-left sm:order-none sm:basis-auto sm:flex-1" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? <ChevronDown className="size-3.5 shrink-0 self-center" /> : <ChevronRight className="size-3.5 shrink-0 self-center" />}
          <span className="break-words">{head}</span>
        </button>
        {e.type === "churn" && <span className="text-xs text-muted-foreground">{Object.entries(e.deliveries).map(([k, n]) => `${DELIVERY[k]?.[0] ?? k} ${n}`).join("、")}</span>}
      </div>
      {open && (
        <ul className="ml-2 mt-1 space-y-0.5 border-l pl-3 text-xs sm:ml-6">
          {e.members.map((m) => (
            <li key={m.key} className="flex flex-wrap gap-x-2">
              <span className="w-24 shrink-0 text-muted-foreground tabular-nums">{when(m.at)}</span>
              <span className="order-last min-w-0 basis-full sm:order-none sm:basis-auto sm:flex-1">{m.text}</span>
              <span className="text-muted-foreground">{DELIVERY[m.delivery]?.[0] ?? m.delivery}</span>
            </li>
          ))}
          {e.count > e.members.length && <li className="text-muted-foreground">……另有 {e.count - e.members.length} 条，关闭聚合可逐条查看</li>}
        </ul>
      )}
    </li>
  )
}

function History({ id, prefs }: { id: number; prefs: ViewPrefs }) {
  const [fold, setFold] = useState(prefs.aggregate_history)
  const [pages, setPages] = useState<Timeline[]>([])
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const fetchPage = useCallback((cursor: string | null) => {
    const q = new URLSearchParams({ limit: "300", fold: String(fold), ...(cursor ? { cursor } : {}) })
    return api<Timeline>(`/exposure/${id}/timeline?${q}`)
  }, [id, fold])
  const load = useCallback((cursor: string | null, reset: boolean) => {
    fetchPage(cursor).then(
      (t) => { setPages((p) => (reset ? [t] : [...p, t])); setError(""); setBusy(false) },
      (e: Error) => { setError(e.message); setBusy(false) },
    )
  }, [fetchPage])
  useEffect(() => load(null, true), [load])
  const entries = pages.flatMap((p) => p.entries)
  const next = pages.at(-1)?.next_cursor ?? null
  const read = pages.reduce((n, p) => n + p.read, 0)
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap items-center gap-3 text-xs text-muted-foreground">
        <label className="flex items-center gap-1.5 text-foreground">
          <input type="checkbox" checked={fold} onChange={() => setFold(!fold)} /> 聚合重复的低价值变化
        </label>
        <span>已读取 {read} 条原始记录。必需端点、非基线新监听、绑定变化和已通知的变化始终逐条显示；聚合只影响显示，原始记录完整保留。</span>
      </div>
      {error && <p className="text-sm text-destructive">{error} <Button size="sm" variant="ghost" onClick={() => { setError(""); load(null, true) }}>重试</Button></p>}
      {!pages.length && !error && <p className="text-xs text-muted-foreground">加载中…</p>}
      {pages.length > 0 && entries.length === 0 && <p className="text-xs text-muted-foreground">暂无记录。</p>}
      <ul className="divide-y">{entries.map((e, i) => <TimelineRow key={e.type === "event" ? e.key : `${e.type}-${i}-${e.members[0]?.key}`} e={e} />)}</ul>
      {next && <Button size="sm" variant="outline" disabled={busy} onClick={() => { setBusy(true); load(next, false) }}>{busy ? "加载中…" : "加载更早的记录"}</Button>}
    </div>
  )
}

// ---- the page ----

type Tab = "current" | "baseline" | "history"

export function NodeDetail({ id, prefs, onBack }: { id: number; prefs: ViewPrefs; onBack: () => void }) {
  const [d, setD] = useState<Detail | null>(null)
  const [error, setError] = useState("")
  const [tab, setTab] = useState<Tab>("current")
  const reload = useCallback(() => {
    api<Detail>(`/exposure/${id}`).then((x) => { setD(x); setError("") }, (e: Error) => setError(e.message))
  }, [id])
  useEffect(reload, [reload])
  const rev = d?.rev
  const onEdit = useCallback(async (body: object, done: string) => {
    try {
      await api(`/exposure/${id}/baseline`, { method: "POST", body: JSON.stringify({ ...body, if_rev: rev }) })
      toast.success(done)
      reload()
      return true
    } catch (e) {
      toast.error((e as Error).message)
      reload()
      return false
    }
  }, [id, reload, rev])
  const missing = d ? missingRequired(d.baseline, d.state) : []
  const attention = d ? d.endpoints.filter(unexpected).length : 0
  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2">
        <Button size="sm" variant="ghost" onClick={onBack}><ArrowLeft /> 全部节点</Button>
        <h2 className="min-w-0 truncate text-base font-medium">{d?.node.name ?? "…"}</h2>
        <Button size="icon" variant="ghost" aria-label="刷新" onClick={reload}><RefreshCw /></Button>
      </div>
      {error && (
        <Card className="flex-row flex-wrap items-center gap-2 p-3 text-sm">
          <span className="text-destructive">{error}</span>
          <Button size="sm" variant="outline" className="ml-auto" onClick={reload}><RefreshCw /> 重试</Button>
        </Card>
      )}
      {!d && !error && <p className="text-sm text-muted-foreground">加载中…</p>}
      {d && (
        <>
          <Header d={d} />
          {d.collector.supported && !d.collector.enabled && <EnableHelp windows={d.node.os.startsWith("Windows")} />}
          {missing.length > 0 && (
            <Card className="flex-row flex-wrap items-center gap-2 border-destructive/40 p-3 text-sm">
              <AlertTriangle className="size-4 text-destructive" />
              <span className="text-destructive">必需端点缺失 {missing.length} 个：</span>
              <span className="min-w-0 flex-1 font-mono text-xs">{missing.slice(0, 6).map(endpoint).join("，")}{missing.length > 6 ? ` 等` : ""}</span>
              {tab !== "baseline" && <Button size="sm" variant="ghost" onClick={() => setTab("baseline")}>查看</Button>}
            </Card>
          )}
          <Segments<Tab> label="视图" value={tab} onPick={setTab} options={[
            { key: "current", label: <>当前观测 <span className="tabular-nums text-muted-foreground">{d.endpoints.length}</span>{attention > 0 && <span className="ml-1 text-destructive tabular-nums">· {attention}</span>}</> },
            { key: "baseline", label: <>预期基线 <span className="tabular-nums text-muted-foreground">{d.baseline.length}</span>{d.collector.initialized && !d.reviewed && <span className="ml-1 text-near">· 待审核</span>}</> },
            { key: "history", label: "变化记录" },
          ]} />
          {tab === "current" && <Observations d={d} prefs={prefs} onEdit={onEdit} />}
          {tab === "baseline" && <Baseline d={d} prefs={prefs} onEdit={onEdit} />}
          {tab === "history" && <History id={id} prefs={prefs} />}
        </>
      )}
    </div>
  )
}
