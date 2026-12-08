// Enhanced fork (Phase 11): 暴露面监控. What each node's agent saw listening
// locally (src/exposure.rs), held against the baseline the administrator
// accepted, with the changes and what was notified. Collection is switched on
// on each node by its own administrator; nothing here can switch it on.
import { useCallback, useEffect, useMemo, useState } from "react"
import { ArrowLeft, Check, Info, RefreshCw, SlidersHorizontal, Trash2 } from "lucide-react"
import { toast } from "sonner"

import { Command, Field, SwitchRow } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"

import { api } from "@/lib/api"
import {
  CLASS, type Config, DELIVERY, type Detail, edition, endpoint, KIND, type NodeRow, type Overview, presence, reliable, standing, stateOf,
} from "@/lib/exposure"

const when = (ts: number) =>
  ts ? new Date(ts * 1000).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false }) : "—"

function StateBadge({ s }: { s: string }) {
  const st = stateOf(s)
  return <Badge variant="outline" className={st.tone} title={st.hint}>{st.label}</Badge>
}

function DeliveryBadge({ d }: { d: string }) {
  const [label, tone] = DELIVERY[d] ?? [d, ""]
  return <Badge variant="outline" className={tone}>{label}</Badge>
}

/** The three things this page keeps apart, said once at the top. */
function Meaning() {
  return (
    <Card className="gap-2 p-4 text-xs leading-relaxed text-muted-foreground">
      <p className="flex items-start gap-2 text-foreground">
        <Info className="mt-0.5 size-4 shrink-0" />
        这里列出的是节点本机的监听观测（agent 在本机看到的 TCP 监听和 UDP 绑定），不是外部扫描结果。
      </p>
      <ul className="ml-6 list-disc space-y-0.5">
        <li><span className="text-foreground">本机监听</span>：有监听不代表公网可达（防火墙、云安全组、NAT 可能拦截）；没有监听也不代表无法访问（Docker 的 DNAT、反向代理）。</li>
        <li><span className="text-foreground">访问方式</span>：在「资产管理 → 服务清单」里手动声明的直接公网、反代、组网等，是你的说明，不是观测。</li>
        <li><span className="text-foreground">外部可达性</span>：本页不做端口扫描，也不提交地址给任何第三方服务；未检测。</li>
      </ul>
      <p>采集需要在各节点本机开启（定制版 Linux agent 或 Windows agent），面板和 hub 都无法远程开启或修改采集内容。只有完整、范围确定的采集才会判定端口消失；离线、未开启、过期或不完整从不被当作「端口已关闭」。</p>
    </Card>
  )
}

function Settings({ config, onClose, onSaved }: { config: Config; onClose: () => void; onSaved: () => void }) {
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
            {sw("new_tcp", "新的非本机 TCP 监听", "不在基线中，经两次独立采集确认")}
            {sw("new_udp", "新的持久 UDP 绑定", "不含仅本机绑定；临时端口范围内的需连续四次采集")}
            {sw("broadened", "绑定范围扩大", "如 127.0.0.1 → 0.0.0.0")}
            {sw("required_gone", "必需端点消失", "只针对基线中标为必需的端点")}
            {sw("gone", "任意端点消失", "默认只记录")}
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
            <p className="text-xs text-muted-foreground">仅本机（loopback）的变化只记录不通知。离线、未开启、不完整或失败的采集不会产生「消失」或「恢复」通知。</p>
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

function NodeList({ data, onOpen }: { data: Overview; onOpen: (id: number) => void }) {
  const rows = [...data.nodes].sort((a, b) => Number(b.enabled) - Number(a.enabled) || a.name.localeCompare(b.name))
  const count = (n: NodeRow, v: number) => (n.supported && n.enabled && n.received ? v : "—")
  return (
    <Card className="gap-0 overflow-x-auto p-0">
      <table className="w-full min-w-[720px] text-sm">
        <thead className="text-left text-xs text-muted-foreground">
          <tr className="border-b">
            <th className="px-4 py-2 font-normal">节点</th>
            <th className="px-2 py-2 font-normal">Agent</th>
            <th className="px-2 py-2 font-normal">采集</th>
            <th className="px-2 py-2 font-normal">最后采集</th>
            <th className="px-2 py-2 text-right font-normal">当前</th>
            <th className="px-2 py-2 text-right font-normal">非基线</th>
            <th className="px-2 py-2 text-right font-normal">待确认</th>
            <th className="px-2 py-2 text-right font-normal">基线</th>
            <th className="px-4 py-2 font-normal" />
          </tr>
        </thead>
        <tbody>
          {rows.map((n) => (
            <tr key={n.id} className="border-b last:border-0 hover:bg-muted/40">
              <td className="px-4 py-2">
                <button className="text-left font-medium hover:underline" onClick={() => onOpen(n.id)}>{n.name}</button>
              </td>
              <td className="px-2 py-2 text-xs text-muted-foreground">{edition(n)}{n.agent_version ? ` ${n.agent_version}` : ""}</td>
              <td className="px-2 py-2"><StateBadge s={n.known ? n.state : "unsupported"} /></td>
              <td className="px-2 py-2 text-xs text-muted-foreground">{n.received ? when(n.at) : "—"}</td>
              <td className="px-2 py-2 text-right tabular-nums">{count(n, n.counts.current)}</td>
              <td className={`px-2 py-2 text-right tabular-nums ${n.counts.unexpected && reliable(n.state) ? "text-destructive" : ""}`}>{count(n, n.counts.unexpected)}</td>
              <td className="px-2 py-2 text-right tabular-nums">{count(n, n.counts.pending)}</td>
              <td className="px-2 py-2 text-right tabular-nums">
                {count(n, n.counts.baseline)}
                {n.initialized && !n.reviewed && <Badge variant="outline" className="ml-1 text-near border-near/40">待审核</Badge>}
              </td>
              <td className="px-4 py-2 text-right">
                <Button size="sm" variant="ghost" onClick={() => onOpen(n.id)}>详情</Button>
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Card>
  )
}

function Collector({ d }: { d: Detail }) {
  const c = d.collector
  const st = stateOf(d.state)
  return (
    <Card className="gap-2 p-4 text-sm">
      <div className="flex flex-wrap items-center gap-2">
        <StateBadge s={d.state} />
        <span className="text-xs text-muted-foreground">{st.hint}</span>
      </div>
      <div className="grid gap-x-6 gap-y-1 text-xs text-muted-foreground sm:grid-cols-2">
        <span>Agent：{edition({ edition: c.edition, os: d.node.os, agent_version: d.node.agent_version })} {d.node.agent_version}</span>
        <span>系统：{d.node.os || "—"}{d.node.kernel ? ` · ${d.node.kernel}` : ""}</span>
        <span>最后采集：{when(c.at)}（第 {c.seq || 0} 次，本次运行）</span>
        <span>计入确认的独立采集：{c.collections}</span>
        <span>范围：{c.scope || "未知"} · 自检：{c.check === "ok" ? "通过（看到自身连接）" : c.check === "failed" ? "失败" : "不适用"}</span>
        <span>来源：{c.sources.map(([n, s]) => `${n} ${s}`).join("，") || "—"}</span>
        <span>读取 {c.rows} 行，用时 {(c.cost_us / 1000).toFixed(1)} ms{c.truncated ? "，已截断" : ""}</span>
        <span>临时端口范围：{c.eph[0]}–{c.eph[1]}</span>
      </div>
      {c.reason && <p className="text-xs text-near">节点说明：{c.reason}</p>}
    </Card>
  )
}

function Endpoints({ d, onEdit }: { d: Detail; onEdit: (body: object, done: string) => Promise<void> }) {
  const [picked, setPicked] = useState<string[]>([])
  const candidates = d.endpoints.filter((e) => !e.expected)
  const pick = (k: string) => setPicked(picked.includes(k) ? picked.filter((x) => x !== k) : [...picked, k])
  return (
    <Card className="gap-3 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-sm font-medium">当前观测（{d.endpoints.length}）</h3>
        <Button size="sm" disabled={!picked.length} onClick={() => onEdit({ add: picked }, `已接受 ${picked.length} 个端点为预期`).then(() => setPicked([]))}>
          <Check /> 接受所选为预期
        </Button>
      </div>
      {!reliable(d.state) && d.endpoints.length > 0 && (
        <p className="text-xs text-near">这是最后一次收到的结果（{stateOf(d.state).label}）；未列出的端点状态未知。</p>
      )}
      {d.endpoints.length === 0 ? (
        <p className="text-xs text-muted-foreground">{reliable(d.state) ? "最近一次完整采集没有监听端点。" : "没有可用的采集结果。"}</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full min-w-[560px] text-sm">
            <thead className="text-left text-xs text-muted-foreground">
              <tr className="border-b">
                <th className="w-8 py-1.5" />
                <th className="py-1.5 font-normal">端点</th>
                <th className="py-1.5 font-normal">绑定范围</th>
                <th className="py-1.5 font-normal">状态</th>
                <th className="py-1.5 text-right font-normal">套接字</th>
              </tr>
            </thead>
            <tbody>
              {d.endpoints.map((e) => {
                const s = standing(e)
                return (
                  <tr key={e.key} className="border-b last:border-0">
                    <td className="py-1.5">
                      {!e.expected && (
                        <input type="checkbox" aria-label={`接受 ${endpoint(e)}`} checked={picked.includes(e.key)} onChange={() => pick(e.key)} />
                      )}
                    </td>
                    <td className="py-1.5 font-mono text-xs">{endpoint(e)}</td>
                    <td className="py-1.5 text-xs">{CLASS[e.class] ?? e.class}</td>
                    <td className={`py-1.5 text-xs ${s.tone}`}>{s.label}</td>
                    <td className="py-1.5 text-right text-xs tabular-nums">{e.sockets}</td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
      {candidates.length > 0 && (
        <p className="text-xs text-muted-foreground">非基线端点不会自动进入基线：确认是预期的服务后，勾选并接受。</p>
      )}
    </Card>
  )
}

function Baseline({ d, onEdit }: { d: Detail; onEdit: (body: object, done: string) => Promise<void> }) {
  const [note, setNote] = useState<Record<string, string>>({})
  return (
    <Card className="gap-3 p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-sm font-medium">
          预期基线（{d.baseline.length}）
          {d.collector.initialized && !d.reviewed && <Badge variant="outline" className="text-near border-near/40">初始基线待审核</Badge>}
        </h3>
        {!d.reviewed && d.baseline.length > 0 && (
          <Button size="sm" variant="outline" onClick={() => onEdit({ reviewed: true }, "已标记为已审核")}>标记已审核</Button>
        )}
      </div>
      {!d.reviewed && d.baseline.some((b) => b.by === "initial") && (
        <p className="text-xs text-muted-foreground">首次完整采集看到的端点已记为初始基线，没有发通知。逐项看过后移除不该有的，再标记已审核。</p>
      )}
      {d.baseline.length === 0 ? (
        <p className="text-xs text-muted-foreground">还没有基线：收到第一次完整采集后自动生成，供审核。</p>
      ) : (
        <div className="overflow-x-auto">
          <table className="w-full min-w-[620px] text-sm">
            <thead className="text-left text-xs text-muted-foreground">
              <tr className="border-b">
                <th className="py-1.5 font-normal">端点</th>
                <th className="py-1.5 font-normal">当前</th>
                <th className="py-1.5 font-normal">必需</th>
                <th className="py-1.5 font-normal">备注</th>
                <th className="py-1.5 font-normal">来源</th>
                <th className="w-8 py-1.5" />
              </tr>
            </thead>
            <tbody>
              {d.baseline.map((b) => {
                const p = presence(b, d.state)
                return (
                  <tr key={b.key} className="border-b last:border-0">
                    <td className="py-1.5 font-mono text-xs">{endpoint(b)}<span className="ml-1 font-sans text-muted-foreground">{CLASS[b.class]}</span></td>
                    <td className={`py-1.5 text-xs ${p.tone}`}>{p.label}</td>
                    <td className="py-1.5">
                      <input type="checkbox" aria-label="必需" checked={b.required}
                        onChange={() => onEdit({ required: { [b.key]: !b.required } }, b.required ? "已取消必需" : "已标为必需")} />
                    </td>
                    <td className="py-1.5">
                      <Input className="h-7 w-40 text-xs" maxLength={60} value={note[b.key] ?? b.note} placeholder="如 nginx"
                        onChange={(e) => setNote({ ...note, [b.key]: e.target.value })}
                        onBlur={() => note[b.key] !== undefined && note[b.key] !== b.note && onEdit({ notes: { [b.key]: note[b.key] } }, "备注已保存")} />
                    </td>
                    <td className="py-1.5 text-xs text-muted-foreground">{b.by === "initial" ? "初始采集" : "管理员"} · {when(b.since)}</td>
                    <td className="py-1.5">
                      <Button size="icon" variant="ghost" aria-label="移出基线" onClick={() => onEdit({ remove: [b.key] }, "已移出基线")}><Trash2 /></Button>
                    </td>
                  </tr>
                )
              })}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}

function History({ d }: { d: Detail }) {
  return (
    <Card className="gap-2 p-4">
      <h3 className="text-sm font-medium">变化记录</h3>
      {d.history.length === 0 ? (
        <p className="text-xs text-muted-foreground">暂无记录。</p>
      ) : (
        <ul className="space-y-1.5">
          {d.history.map((h) => (
            <li key={h.key} className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 text-sm">
              <span className="w-24 shrink-0 text-xs text-muted-foreground tabular-nums">{when(h.change.at)}</span>
              <Badge variant="outline" className="text-xs">{KIND[h.change.kind] ?? h.change.kind}</Badge>
              <span className="min-w-0 flex-1">{h.text}</span>
              <DeliveryBadge d={h.change.delivery} />
            </li>
          ))}
        </ul>
      )}
    </Card>
  )
}

function NodeDetail({ id, onBack }: { id: number; onBack: () => void }) {
  const [d, setD] = useState<Detail | null>(null)
  const [error, setError] = useState("")
  const reload = useCallback(() => {
    api<Detail>(`/exposure/${id}`).then((x) => { setD(x); setError("") }, (e: Error) => setError(e.message))
  }, [id])
  useEffect(reload, [reload])
  const onEdit = useCallback(async (body: object, done: string) => {
    try {
      await api(`/exposure/${id}/baseline`, { method: "POST", body: JSON.stringify(body) })
      toast.success(done)
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    }
  }, [id, reload])
  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2">
        <Button size="sm" variant="ghost" onClick={onBack}><ArrowLeft /> 全部节点</Button>
        <h2 className="text-base font-medium">{d?.node.name ?? "…"}</h2>
        <Button size="icon" variant="ghost" aria-label="刷新" onClick={reload}><RefreshCw /></Button>
      </div>
      {error && <p className="text-sm text-destructive">{error}</p>}
      {d && (
        <>
          <Collector d={d} />
          {d.collector.supported && !d.collector.enabled && <EnableHelp windows={d.node.os.startsWith("Windows")} />}
          <Endpoints d={d} onEdit={onEdit} />
          <Baseline d={d} onEdit={onEdit} />
          <History d={d} />
        </>
      )}
    </div>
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

export function Exposure() {
  const [data, setData] = useState<Overview | null>(null)
  const [error, setError] = useState("")
  const [open, setOpen] = useState<number | null>(() => {
    const id = Number(new URLSearchParams(window.location.search).get("node"))
    return Number.isFinite(id) && id > 0 ? id : null
  })
  const [settings, setSettings] = useState(false)
  const reload = useCallback(() => {
    api<Overview>("/exposure").then((d) => { setData(d); setError("") }, (e: Error) => setError(e.message))
  }, [])
  useEffect(reload, [reload])
  const totals = useMemo(() => {
    const on = data?.nodes.filter((n) => n.supported && n.enabled) ?? []
    return {
      on: on.length,
      supported: data?.nodes.filter((n) => n.supported).length ?? 0,
      unexpected: on.filter((n) => reliable(n.state)).reduce((s, n) => s + n.counts.unexpected, 0),
      unreliable: on.filter((n) => !reliable(n.state)).length,
      review: on.filter((n) => n.initialized && !n.reviewed).length,
    }
  }, [data])
  if (open !== null) return <NodeDetail id={open} onBack={() => { setOpen(null); reload() }} />
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-base font-medium">暴露面监控</h2>
          {data && (
            <p className="text-xs text-muted-foreground">
              {totals.on} 台已开启采集（{totals.supported} 台 agent 支持，共 {data.nodes.length} 台）
              {totals.unexpected > 0 && <> · <span className="text-destructive">{totals.unexpected} 个非基线端点</span></>}
              {totals.unreliable > 0 && <> · {totals.unreliable} 台结果不完整或不可用</>}
              {totals.review > 0 && <> · {totals.review} 台初始基线待审核</>}
              {" · "}通知{data.config.enabled ? "已开启" : "未开启"}
            </p>
          )}
        </div>
        <div className="flex gap-2">
          <Button size="sm" variant="outline" onClick={reload}><RefreshCw /> 刷新</Button>
          <Button size="sm" variant="outline" disabled={!data} onClick={() => setSettings(true)}><SlidersHorizontal /> 通知设置</Button>
        </div>
      </div>
      {error && <p className="text-sm text-destructive">{error}</p>}
      <Meaning />
      {data && <NodeList data={data} onOpen={setOpen} />}
      {settings && data && <Settings config={data.config} onClose={() => setSettings(false)} onSaved={reload} />}
    </div>
  )
}
