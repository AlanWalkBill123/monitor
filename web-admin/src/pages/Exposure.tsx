// Enhanced fork (Phase 11; overview reworked in exposure UX v2): 暴露面监控.
// What each node's agent saw listening locally (src/exposure.rs), held against
// the baseline the administrator accepted. The overview leads with what needs
// a look; a node opens in pages/ExposureNode.tsx. Collection is switched on
// on each node by its own administrator; nothing here can switch it on.
import { useCallback, useEffect, useMemo, useState } from "react"
import { Eye, Info, RefreshCw, SlidersHorizontal } from "lucide-react"
import { toast } from "sonner"

import { Field, SwitchRow } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

import { api, byName, groupsOf } from "@/lib/api"
import { type Config, edition, type NodeRow, type Overview, STATE } from "@/lib/exposure"
import {
  attentionOf, collectionProblem, DEFAULT_VIEW, missingOf, monitored, needsReview, priority, type ViewPrefs,
} from "@/lib/exposureGroups"
import { isWindows } from "@/lib/windows"

import { NodeDetail, StateBadge, when } from "./ExposureNode"

/** Always visible: what a local observation is not. The rest folds away. */
function Meaning() {
  return (
    <Card className="gap-1 p-3 text-xs leading-relaxed text-muted-foreground">
      <p className="flex items-start gap-2 text-foreground">
        <Info className="mt-0.5 size-4 shrink-0" />
        这里是节点本机的监听观测，不是外部扫描：有监听不代表公网可达，没有监听也不代表无法访问。
      </p>
      <details className="ml-6">
        <summary className="cursor-pointer select-none">说明</summary>
        <ul className="mt-1 list-disc space-y-0.5 pl-4">
          <li><span className="text-foreground">本机监听</span>：防火墙、云安全组、NAT 可能拦截有监听的端口；Docker 的 DNAT、反向代理可能让未监听的服务可访问。</li>
          <li><span className="text-foreground">访问方式</span>：在「资产管理 → 服务清单」里手动声明的直接公网、反代、组网等，是你的说明，不是观测。</li>
          <li><span className="text-foreground">外部可达性</span>：本页不做端口扫描，也不提交地址给任何第三方服务；未检测。</li>
          <li><span className="text-foreground">IPv4 / IPv6</span>：观测到的套接字地址族。IPv6 通配监听在部分系统上也接受 IPv4，不据此推断实际支持的协议。</li>
          <li><span className="text-foreground">服务名称</span>：按系统、协议、端口和绑定地址推测，未观测进程；推测为系统服务不等于安全。</li>
          <li>采集需要在各节点本机开启（定制版 Linux agent 或 Windows agent），面板和 hub 都无法远程开启或修改采集内容。只有完整、范围确定的采集才会判定端口消失；离线、未开启、过期或不完整从不被当作「端口已关闭」。</li>
        </ul>
      </details>
    </Card>
  )
}

function NoticeSettings({ config, onClose, onSaved }: { config: Config; onClose: () => void; onSaved: () => void }) {
  const [c, setC] = useState(config)
  const [busy, setBusy] = useState(false)
  async function save() {
    setBusy(true)
    try {
      await api("/exposure/config", { method: "PUT", body: JSON.stringify(c) })
      toast.success("已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const sw = (k: keyof Config, label: string, hint?: string) => (
    <SwitchRow label={label} hint={hint} checked={c[k] as boolean} onChange={(v) => setC({ ...c, [k]: v })} />
  )
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>暴露面通知</DialogTitle>
          <DialogDescription>变化总会记录在节点的变化记录里；这里决定哪些变化要发通知、发到哪里。渠道在「通知」页配置，失败时沿用巡检报告的一次自动重试设置。</DialogDescription>
        </DialogHeader>
        <div className="space-y-3">
          {sw("enabled", "发送暴露面通知", "默认关闭")}
          <div className={c.enabled ? "space-y-3" : "pointer-events-none space-y-3 opacity-50"}>
            {sw("new_tcp", "新的非本机 TCP 监听", "不在基线中，经两次独立采集确认；含新出现的 IPv6 监听")}
            {sw("new_udp", "新的持久 UDP 绑定", "不含仅本机绑定；临时端口范围内的需连续四次采集")}
            {sw("broadened", "绑定范围扩大", "如 127.0.0.1 → 0.0.0.0")}
            {sw("required_gone", "必需端点消失", "只针对基线中标为必需的端点，含仅本机的必需端点")}
            {sw("gone", "任意端点消失", "默认只记录；仅本机端点的消失始终只记录")}
            <div className="flex flex-wrap items-center gap-4 text-sm">
              <span className="text-muted-foreground">发往</span>
              {[["telegram", "Telegram"], ["webhook", "Webhook（如企业微信）"]].map(([id, label]) => (
                <label key={id} className="flex items-center gap-1.5">
                  <input type="checkbox" checked={c.channels.includes(id)}
                    onChange={() => setC({ ...c, channels: c.channels.includes(id) ? c.channels.filter((x) => x !== id) : [...c.channels, id] })} />
                  {label}
                </label>
              ))}
            </div>
            <p className="text-xs text-muted-foreground">普通仅本机（loopback）端点的出现和消失只记录不通知；仅本机的服务改为监听所有地址或非本机地址时，仍按「绑定范围扩大」或「新监听」通知。离线、未开启、不完整或失败的采集不会产生「消失」或「恢复」通知。</p>
          </div>
          <div className="grid grid-cols-2 gap-3">
            <Field label="冷却时间（小时）" hint="同一端点同类变化在此期间不重复通知">
              <Input type="number" min={1} max={720} value={c.cooldown_hours} onChange={(e) => setC({ ...c, cooldown_hours: Number(e.target.value) })} />
            </Field>
            <Field label="变化记录保留（天）" hint="最多两万条">
              <Input type="number" min={7} max={365} value={c.retention_days} onChange={(e) => setC({ ...c, retention_days: Number(e.target.value) })} />
            </Field>
          </div>
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>取消</Button>
          <Button onClick={save} disabled={busy}>保存</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function ViewSettings({ view, onClose, onSaved }: { view: ViewPrefs; onClose: () => void; onSaved: () => void }) {
  const [v, setV] = useState(view)
  const [busy, setBusy] = useState(false)
  async function save() {
    setBusy(true)
    try {
      await api("/exposure/view", { method: "PUT", body: JSON.stringify(v) })
      toast.success("已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const sw = (k: keyof ViewPrefs, label: string, hint?: string) => (
    <SwitchRow label={label} hint={hint} checked={v[k]} onChange={(x) => setV({ ...v, [k]: x })} />
  )
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-lg">
        <DialogHeader>
          <DialogTitle>显示偏好</DialogTitle>
          <DialogDescription>只影响本页如何显示，不改变采集结果、基线、备注、确认规则、通知或历史记录，也不影响外部接入（AI）读到的数据。</DialogDescription>
        </DialogHeader>
        <div className="space-y-3">
          {sw("hide_loopback", "折叠仅本机端点", "需要关注的端点和必需端点缺失始终显示")}
          {sw("collapse_link_local", "折叠链路本地端点")}
          {sw("merge_families", "合并兼容的 IPv4 / IPv6 观测", "协议、端口、绑定范围和推测服务都一致才合并；展开可见每个原始端点")}
          {sw("identify_services", "按端口推测常见服务", "推测不等于观测，也不等于可信")}
          {sw("suggest_notes", "提供推荐备注", "只在你确认时写入，默认不覆盖已有备注")}
          {sw("aggregate_history", "聚合重复的低价值变化", "重要事件始终逐条显示；原始记录完整保留")}
          {sw("collapse_absent", "折叠当前未监听的非必需基线端点")}
          <p className="text-xs text-muted-foreground">没有「自动信任未知端点」或「忽略所有高端口」这样的选项：未知端点始终需要你确认。</p>
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={onClose}>取消</Button>
          <Button onClick={save} disabled={busy}>保存</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

type Pick = "all" | "attention" | "missing" | "review" | "problem"

function Tile({ label, value, sub, tone = "", active, onClick }: { label: string; value: React.ReactNode; sub?: string; tone?: string; active?: boolean; onClick?: () => void }) {
  return (
    <button type="button" onClick={onClick} disabled={!onClick} aria-pressed={active}
      className={`rounded-xl border bg-card p-3 text-left transition-colors ${onClick ? "hover:bg-muted/40" : ""} ${active ? "ring-2 ring-ring" : ""}`}>
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`text-xl font-medium tabular-nums ${tone}`}>{value}</div>
      {sub && <div className="text-xs text-muted-foreground">{sub}</div>}
    </button>
  )
}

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

function Flags({ n }: { n: NodeRow }) {
  const a = attentionOf(n)
  const m = missingOf(n)
  return (
    <div className="flex flex-wrap gap-1">
      {a > 0 && <Badge variant="outline" className="text-destructive border-destructive/40">非预期 {a}</Badge>}
      {m > 0 && <Badge variant="outline" className="text-destructive border-destructive/40">必需缺失 {m}</Badge>}
      {needsReview(n) && <Badge variant="outline" className="text-near border-near/40">基线待审核</Badge>}
      {collectionProblem(n) && <Badge variant="outline" className="text-near border-near/40">{STATE[n.state]?.label ?? n.state}</Badge>}
      {priority(n) === 4 && <span className="text-xs text-muted-foreground">正常</span>}
    </div>
  )
}

function NodeTable({ rows, onOpen }: { rows: NodeRow[]; onOpen: (id: number) => void }) {
  const count = (n: NodeRow, v: number) => (monitored(n) && n.received ? v : "—")
  return (
    <Card className="gap-0 overflow-x-auto p-0">
      <table className="w-full min-w-[720px] text-sm">
        <thead className="text-left text-xs text-muted-foreground">
          <tr className="border-b">
            <th className="px-4 py-2 font-normal">节点</th>
            <th className="px-2 py-2 font-normal">Agent</th>
            <th className="px-2 py-2 font-normal">采集</th>
            <th className="px-2 py-2 font-normal">需要关注</th>
            <th className="px-2 py-2 font-normal">最后采集</th>
            <th className="px-2 py-2 text-right font-normal">当前</th>
            <th className="px-2 py-2 text-right font-normal">基线</th>
            <th className="px-4 py-2 font-normal" />
          </tr>
        </thead>
        <tbody>
          {rows.map((n) => (
            <tr key={n.id} className="border-b last:border-0 hover:bg-muted/40">
              <td className="px-4 py-2">
                <button className="text-left font-medium hover:underline" onClick={() => onOpen(n.id)}>{n.name}</button>
                {n.group && <span className="ml-1.5 text-xs text-muted-foreground">{n.group}</span>}
              </td>
              <td className="px-2 py-2 text-xs text-muted-foreground">{edition(n)}{n.agent_version ? ` ${n.agent_version}` : ""}</td>
              <td className="px-2 py-2"><StateBadge s={n.known ? n.state : "unsupported"} /></td>
              <td className="px-2 py-2"><Flags n={n} /></td>
              <td className="px-2 py-2 text-xs text-muted-foreground">{n.received ? when(n.at) : "—"}</td>
              <td className="px-2 py-2 text-right tabular-nums">{count(n, n.counts.current)}</td>
              <td className="px-2 py-2 text-right tabular-nums">{count(n, n.counts.baseline)}</td>
              <td className="px-4 py-2 text-right"><Button size="sm" variant="ghost" onClick={() => onOpen(n.id)}>详情</Button></td>
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  )
}

export function Exposure() {
  const [data, setData] = useState<Overview | null>(null)
  const [error, setError] = useState("")
  const [open, setOpen] = useState<number | null>(() => {
    const id = Number(new URLSearchParams(window.location.search).get("node"))
    return Number.isFinite(id) && id > 0 ? id : null
  })
  const [dialog, setDialog] = useState<"notice" | "view" | null>(null)
  const [q, setQ] = useState("")
  const [group, setGroup] = useState("all")
  const [os, setOs] = useState("all")
  const [state, setState] = useState("all")
  const [pick, setPick] = useState<Pick>("all")
  const reload = useCallback(() => {
    api<Overview>("/exposure").then((d) => { setData(d); setError("") }, (e: Error) => setError(e.message))
  }, [])
  useEffect(reload, [reload])
  const view = data?.view ?? DEFAULT_VIEW
  const nodes = useMemo(() => data?.nodes ?? [], [data])
  const on = useMemo(() => nodes.filter(monitored), [nodes])
  const totals = useMemo(() => ({
    ok: on.filter((n) => n.state === "ok").length,
    attention: on.reduce((s, n) => s + attentionOf(n), 0),
    attentionNodes: on.filter((n) => attentionOf(n) > 0).length,
    missing: on.reduce((s, n) => s + missingOf(n), 0),
    missingNodes: on.filter((n) => missingOf(n) > 0).length,
    review: on.filter(needsReview).length,
    problem: on.filter(collectionProblem).length,
    supported: nodes.filter((n) => n.supported).length,
  }), [on, nodes])
  const shown = useMemo(() => {
    const text = q.trim().toLowerCase()
    const keep = (n: NodeRow) =>
      (!text || n.name.toLowerCase().includes(text)) &&
      (group === "all" || (group === "none" ? !n.group : n.group === group)) &&
      (os === "all" || (os === "windows") === isWindows(n)) &&
      (state === "all" || (state === "ok" ? n.state === "ok" : n.state !== "ok")) &&
      (pick === "all" ||
        (pick === "attention" && attentionOf(n) > 0) ||
        (pick === "missing" && missingOf(n) > 0) ||
        (pick === "review" && needsReview(n)) ||
        (pick === "problem" && collectionProblem(n)))
    const list = byName(nodes.filter(keep))
    return {
      monitored: list.filter(monitored).sort((a, b) => priority(a) - priority(b)),
      other: list.filter((n) => !monitored(n)),
    }
  }, [nodes, q, group, os, state, pick])
  const toggle = (p: Pick) => setPick(pick === p ? "all" : p)
  if (open !== null) return <NodeDetail id={open} prefs={view} onBack={() => { setOpen(null); reload() }} />
  const groups = groupsOf(nodes)
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-base font-medium">暴露面监控</h2>
          {data && <p className="text-xs text-muted-foreground">通知{data.config.enabled ? "已开启" : "未开启"}</p>}
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={reload}><RefreshCw /> 刷新</Button>
          <Button size="sm" variant="outline" disabled={!data} onClick={() => setDialog("view")}><Eye /> 显示偏好</Button>
          <Button size="sm" variant="outline" disabled={!data} onClick={() => setDialog("notice")}><SlidersHorizontal /> 通知设置</Button>
        </div>
      </div>
      {error && (
        <Card className="flex-row flex-wrap items-center gap-2 p-3 text-sm">
          <span className="text-destructive">{error}</span>
          <Button size="sm" variant="outline" className="ml-auto" onClick={reload}><RefreshCw /> 重试</Button>
        </Card>
      )}
      <Meaning />
      {!data && !error && <p className="text-sm text-muted-foreground">加载中…</p>}
      {data && (
        <>
          <div className="grid grid-cols-2 gap-2 sm:grid-cols-3 lg:grid-cols-6">
            <Tile label="采集覆盖" value={<>{on.length}<span className="text-sm text-muted-foreground"> / {nodes.length}</span></>} sub={`${totals.supported} 台 agent 支持`} />
            <Tile label="采集正常" value={totals.ok} sub="完整且未过期" />
            <Tile label="非预期端点" value={totals.attention} sub={totals.attentionNodes ? `${totals.attentionNodes} 台节点` : "已确认、不在基线"} tone={totals.attention ? "text-destructive" : ""}
              active={pick === "attention"} onClick={() => toggle("attention")} />
            <Tile label="必需端点缺失" value={totals.missing} sub={totals.missingNodes ? `${totals.missingNodes} 台节点` : "仅据完整采集"} tone={totals.missing ? "text-destructive" : ""}
              active={pick === "missing"} onClick={() => toggle("missing")} />
            <Tile label="基线待审核" value={totals.review} sub="台节点" tone={totals.review ? "text-near" : ""} active={pick === "review"} onClick={() => toggle("review")} />
            <Tile label="采集异常" value={totals.problem} sub="不完整、失败、过期或离线" tone={totals.problem ? "text-near" : ""} active={pick === "problem"} onClick={() => toggle("problem")} />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Input className="h-8 w-44" placeholder="搜索节点" value={q} onChange={(e) => setQ(e.target.value)} aria-label="搜索节点" />
            {groups.length > 0 && <Picker label="分组" value={group} options={[...groups.map((g): [string, string] => [g, g]), ["none", "未分组"]]} onPick={setGroup} />}
            <Picker label="系统" value={os} options={[["linux", "Linux"], ["windows", "Windows"]]} onPick={setOs} />
            <Picker label="采集状态" value={state} options={[["ok", "正常"], ["problem", "异常"]]} onPick={setState} />
            <Picker label="关注项" value={pick} options={[["attention", "有非预期端点"], ["missing", "必需端点缺失"], ["review", "基线待审核"], ["problem", "采集异常"]]} onPick={(v) => setPick(v as Pick)} />
          </div>
          {shown.monitored.length ? (
            <NodeTable rows={shown.monitored} onOpen={setOpen} />
          ) : (
            <Card className="p-4 text-sm text-muted-foreground">{on.length ? "没有符合筛选条件的节点。" : "还没有节点开启采集：需要定制版 Linux agent 或 Windows agent，并在节点本机开启。"}</Card>
          )}
          {shown.other.length > 0 && (
            <details className="rounded-xl border">
              <summary className="cursor-pointer select-none px-4 py-2 text-sm">
                未开启或不支持采集的节点 <span className="text-xs text-muted-foreground tabular-nums">{shown.other.length}</span>
                <span className="ml-2 text-xs text-muted-foreground">不是「没有端口」：这些节点没有采集结果</span>
              </summary>
              <div className="border-t"><NodeTable rows={shown.other} onOpen={setOpen} /></div>
            </details>
          )}
        </>
      )}
      {dialog === "notice" && data && <NoticeSettings config={data.config} onClose={() => setDialog(null)} onSaved={reload} />}
      {dialog === "view" && data && <ViewSettings view={view} onClose={() => setDialog(null)} onSaved={reload} />}
    </div>
  )
}
