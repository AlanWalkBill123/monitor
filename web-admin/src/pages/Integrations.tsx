// Enhanced fork (Phase 12): 外部接入. Credentials for AI assistants and
// scripts, the optional AI listener's state, its access log, the API document
// and connection recipes (src/ai/, custom/AI.md). Read-only for the
// assistants: nothing here gives them a way to change the hub.
import { useCallback, useEffect, useMemo, useState } from "react"
import { AlertTriangle, Download, KeyRound, Plug, Plus, RefreshCw, RotateCw, Settings2, ShieldOff, Trash2 } from "lucide-react"
import { toast } from "sonner"

import { Command, copy, Field, Segments, SwitchRow } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

import { api } from "@/lib/api"
import {
  ago, ASSISTANT, type AuditEvent, baseUrl, CLOUD, type Config, type Credential, daysLeft, type Draft, draftError, nodeSummary, REASON,
  recipes, SCOPE, sensitive, type Status, STATUS, VOID_REASON, when,
} from "@/lib/integrations"

type Tab = "creds" | "log" | "docs" | "connect"

function Header({ s, reload, onSettings }: { s: Status; reload: () => void; onSettings: () => void }) {
  const [confirm, setConfirm] = useState<"on" | "off" | "void" | null>(null)
  const [busy, setBusy] = useState(false)
  const listening = s.listener.configured !== ""
  async function setEnabled(on: boolean) {
    setBusy(true)
    try {
      await api("/ai-admin/config", { method: "PUT", body: JSON.stringify({ ...s.config, enabled: on }) })
      toast.success(on ? "外部接入已启用" : "外部接入已停用")
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
      setConfirm(null)
    }
  }
  async function voidAll() {
    setBusy(true)
    try {
      await api("/ai-admin/invalidate-all", { method: "POST" })
      toast.success("全部凭据已作废，外部接入已停用")
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
      setConfirm(null)
    }
  }
  const state = !listening
    ? ["未监听", "text-muted-foreground", "hub 启动时没有 --ai-listen 参数，外部接入端口不存在。凭据可以先建好。"]
    : !s.listener.bound
      ? ["监听失败", "text-destructive", `无法绑定 ${s.listener.configured}：${s.listener.error}。每分钟重试一次，监控不受影响。`]
      : s.enabled
        ? ["已启用", "text-foreground", `监听 ${s.listener.configured}`]
        : ["已停用", "text-near", `监听 ${s.listener.configured}，所有请求返回 503`]
  return (
    <Card className="gap-3 p-4">
      <div className="flex flex-wrap items-center gap-3">
        <Plug className="size-5" />
        <span className="text-base font-medium">外部接入</span>
        <Badge variant="outline" className={state[1]}>{state[0]}</Badge>
        <span className="text-xs text-muted-foreground">{state[2]}</span>
        <div className="ml-auto flex flex-wrap gap-2">
          <Button size="sm" variant="ghost" onClick={reload} aria-label="刷新"><RefreshCw className="size-4" /></Button>
          <Button size="sm" variant="outline" onClick={onSettings}><Settings2 className="size-4" />设置</Button>
          {s.enabled ? (
            <Button size="sm" variant="destructive" disabled={busy} onClick={() => setConfirm("off")}><ShieldOff className="size-4" />紧急停用</Button>
          ) : (
            <Button size="sm" disabled={busy || !!s.state_problem} onClick={() => setConfirm("on")}>启用</Button>
          )}
        </div>
      </div>
      {s.state_problem && (
        <p className="flex items-start gap-2 text-sm text-destructive">
          <AlertTriangle className="mt-0.5 size-4 shrink-0" />AI 状态文件不可用，所有凭据都被拒绝：{s.state_problem}
        </p>
      )}
      <div className="grid gap-x-6 gap-y-1 text-sm sm:grid-cols-2 lg:grid-cols-4">
        <span>今日 请求 <b>{s.today.served}</b> · 拒绝 <b>{s.today.refused}</b> · 限流 <b>{s.today.rate_limited}</b></span>
        <span>允许来源 {s.listener.allow_peers.length ? s.listener.allow_peers.join("、") : <span className="text-near">未限制（建议 --ai-allow-peer）</span>}</span>
        <span>拒绝连接 {s.refused_peers} 次</span>
        <span>访问地址 {s.config.base_url || <span className="text-muted-foreground">未设置</span>}</span>
      </div>
      <div className="flex flex-wrap items-start gap-x-4 gap-y-1 text-xs text-muted-foreground">
        <span className="flex items-center gap-1"><AlertTriangle className="size-3.5 text-near" />进程内隔离：AI 接口与监控共用同一进程，独立路由但不是沙箱。</span>
        <span>本版本只支持 NetBird 内网访问；公网路由与 OAuth（ChatGPT 等云端助手）在下一阶段。</span>
        <button type="button" className="ml-auto text-destructive underline-offset-2 hover:underline" onClick={() => setConfirm("void")}>全部作废…</button>
      </div>
      <Dialog open={confirm !== null} onOpenChange={(o) => !o && setConfirm(null)}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>{confirm === "on" ? "启用外部接入" : confirm === "off" ? "紧急停用" : "全部作废"}</DialogTitle>
            <DialogDescription>
              {confirm === "on" && "持有有效凭据的助手将能按各自的节点和数据范围只读访问监控数据。确认 Docker 端口发布和主机防火墙已按 custom/AI.md 配置。"}
              {confirm === "off" && "立即停止所有 AI 请求（返回 503）。凭据保留，之后可以重新启用。"}
              {confirm === "void" && "所有现有凭据立即作废且不能恢复，只能重新签发；外部接入同时停用。用于整机快照回滚、怀疑泄露等情况。"}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setConfirm(null)}>取消</Button>
            {confirm === "on" && <Button disabled={busy} onClick={() => setEnabled(true)}>启用</Button>}
            {confirm === "off" && <Button variant="destructive" disabled={busy} onClick={() => setEnabled(false)}>停用</Button>}
            {confirm === "void" && <Button variant="destructive" disabled={busy} onClick={voidAll}>全部作废</Button>}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  )
}

function SettingsDialog({ s, onClose, onSaved }: { s: Status; onClose: () => void; onSaved: () => void }) {
  const [c, setC] = useState<Config>(s.config)
  const [hosts, setHosts] = useState(s.config.allowed_hosts.join("\n"))
  const [busy, setBusy] = useState(false)
  async function save() {
    setBusy(true)
    try {
      const allowed_hosts = hosts.split(/\s+/).map((h) => h.trim()).filter(Boolean)
      await api("/ai-admin/config", { method: "PUT", body: JSON.stringify({ ...c, allowed_hosts }) })
      toast.success("已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  // Before a rollback to a build without 外部接入, or to start over.
  async function wipe() {
    if (!window.confirm("删除全部凭据、访问日志和外部接入设置？所有凭据立即失效，且不可恢复。")) return
    setBusy(true)
    try {
      await api("/ai-admin/data", { method: "DELETE" })
      toast.success("已删除全部接入数据")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const num = (k: "global_per_min" | "history_per_min" | "audit_days") => (
    <Input type="number" value={c[k]} onChange={(e) => setC({ ...c, [k]: Number(e.target.value) })} />
  )
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-h-[90vh] max-w-lg overflow-y-auto">
        <DialogHeader>
          <DialogTitle>外部接入设置</DialogTitle>
          <DialogDescription>监听地址和允许的来源由启动参数 --ai-listen、--ai-allow-peer 决定，这里不能修改。</DialogDescription>
        </DialogHeader>
        <div className="space-y-4">
          <Field label="访问地址" hint="助手连接用的地址，只用于生成连接说明，例如 http://100.x.y.z:28082">
            <Input value={c.base_url} placeholder="http://<Hub 的 NetBird IP>:28082" onChange={(e) => setC({ ...c, base_url: e.target.value })} />
          </Field>
          <Field label="允许的主机名" hint="IP 地址总是允许；用域名访问时在此列出（每行一个），其他主机名一律拒绝，防止 DNS 重绑定">
            <textarea className="min-h-16 w-full rounded-md border bg-transparent px-3 py-2 text-sm" value={hosts} onChange={(e) => setHosts(e.target.value)} />
          </Field>
          <div className="grid grid-cols-3 gap-3">
            <Field label="全局/分钟">{num("global_per_min")}</Field>
            <Field label="历史查询/分钟" hint="每个凭据">{num("history_per_min")}</Field>
            <Field label="日志保留（天）">{num("audit_days")}</Field>
          </div>
          <div className="space-y-3">
            <p className="text-sm font-medium">安全通知</p>
            <SwitchRow label="已撤销、过期或作废的凭据仍被使用" checked={c.notify.dead_token} onChange={(v) => setC({ ...c, notify: { ...c.notify, dead_token: v } })} />
            <SwitchRow label="启用、停用和全部作废" checked={c.notify.switch} onChange={(v) => setC({ ...c, notify: { ...c.notify, switch: v } })} />
            <SwitchRow label="某地址多次使用无效凭据被暂时封禁" checked={c.notify.lockout} onChange={(v) => setC({ ...c, notify: { ...c.notify, lockout: v } })} />
            <p className="text-xs text-muted-foreground">经已配置的通知渠道发送。同一事件 6 小时内只通知一次（重复次数合并到下一条），所有安全通知每小时最多 6 条，其余记入访问日志。</p>
          </div>
        </div>
        <DialogFooter className="items-center">
          <button type="button" className="mr-auto text-xs text-destructive underline-offset-2 hover:underline" disabled={busy} onClick={wipe}>
            删除全部接入数据…
          </button>
          <Button variant="outline" onClick={onClose}>取消</Button>
          <Button onClick={save} disabled={busy}>保存</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

const blank = (s: Status): Draft => ({
  name: "", assistant: "claude_code", protocols: ["mcp"], nodes: { mode: "", ids: [], groups: [] },
  scopes: [...s.default_scopes], days: s.max_days, rate: 60,
})

function CredDialog({ s, edit, onClose, onDone }: {
  s: Status
  edit: Credential | null
  onClose: () => void
  onDone: (secret: { id: string; secret: string; assistant: string } | null) => void
}) {
  const [d, setD] = useState<Draft>(() =>
    edit
      ? { name: edit.name, assistant: edit.assistant, protocols: edit.protocols, nodes: edit.nodes, scopes: edit.scopes, days: s.max_days, rate: edit.rate }
      : blank(s),
  )
  const [busy, setBusy] = useState(false)
  const groups = useMemo(() => [...new Set(s.nodes.map((n) => n.group).filter(Boolean))].sort(), [s.nodes])
  const error = draftError(d, s.max_days)
  const toggle = <T,>(list: T[], v: T) => (list.includes(v) ? list.filter((x) => x !== v) : [...list, v])
  async function save() {
    setBusy(true)
    try {
      const body = JSON.stringify({ name: d.name, assistant: d.assistant, protocols: d.protocols, nodes: d.nodes, scopes: d.scopes, rate: d.rate, ...(edit ? {} : { days: d.days }) })
      if (edit) {
        await api(`/ai-admin/credentials/${edit.id}`, { method: "PUT", body })
        toast.success("已保存")
        onDone(null)
      } else {
        const r = await api<{ id: string; secret: string }>("/ai-admin/credentials", { method: "POST", body })
        onDone({ ...r, assistant: d.assistant })
      }
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const mode = (m: Draft["nodes"]["mode"], label: string) => (
    <label className="flex items-center gap-1.5 text-sm">
      <input type="radio" name="nodes" checked={d.nodes.mode === m} onChange={() => setD({ ...d, nodes: { ...d.nodes, mode: m } })} />
      {label}
    </label>
  )
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-h-[90vh] max-w-xl overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{edit ? "编辑凭据" : "新建凭据"}</DialogTitle>
          <DialogDescription>每个助手单独一个凭据，只给需要的节点和数据。凭据只能读取，不能修改任何设置或执行命令。</DialogDescription>
        </DialogHeader>
        <div className="space-y-4">
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="名称"><Input value={d.name} maxLength={40} placeholder="laptop-claude" onChange={(e) => setD({ ...d, name: e.target.value })} /></Field>
            <Field label="助手">
              <Select value={d.assistant} onValueChange={(v) => setD({ ...d, assistant: v })}>
                <SelectTrigger className="w-full"><SelectValue /></SelectTrigger>
                <SelectContent position="popper">
                  {s.assistants.map((a) => <SelectItem key={a} value={a}>{ASSISTANT[a] ?? a}{CLOUD.has(a) ? "（云端，下一阶段）" : ""}</SelectItem>)}
                </SelectContent>
              </Select>
            </Field>
          </div>
          {CLOUD.has(d.assistant) && (
            <p className="text-xs text-near">云端助手从厂商服务器连接，无法访问 NetBird 内网地址；公网路由（Grok Bot、xAI API 用静态凭据）和 OAuth（ChatGPT 等）在下一阶段开放。现在签发的凭据在那之前无法被它使用。</p>
          )}
          <Field label="协议">
            <div className="flex gap-4 text-sm">
              {[["mcp", "MCP"], ["api", "REST API"]].map(([k, l]) => (
                <label key={k} className="flex items-center gap-1.5"><input type="checkbox" checked={d.protocols.includes(k)} onChange={() => setD({ ...d, protocols: toggle(d.protocols, k) })} />{l}</label>
              ))}
            </div>
          </Field>
          <Field label="节点" hint="必须明确选择。分组在每次请求时重新解析：节点移出分组后立即不再可见。">
            <div className="flex flex-wrap gap-4">{mode("all", "全部（含以后新增）")}{mode("ids", "指定节点")}{mode("groups", "按分组")}</div>
            {d.nodes.mode === "ids" && (
              <div className="grid max-h-40 grid-cols-2 gap-1 overflow-y-auto rounded-md border p-2 text-sm sm:grid-cols-3">
                {s.nodes.map((n) => (
                  <label key={n.id} className="flex items-center gap-1.5 truncate">
                    <input type="checkbox" checked={d.nodes.ids.includes(n.id)} onChange={() => setD({ ...d, nodes: { ...d.nodes, ids: toggle(d.nodes.ids, n.id) } })} />
                    <span className="truncate">{n.name}</span>
                  </label>
                ))}
              </div>
            )}
            {d.nodes.mode === "groups" && (
              groups.length ? (
                <div className="flex flex-wrap gap-3 rounded-md border p-2 text-sm">
                  {groups.map((g) => (
                    <label key={g} className="flex items-center gap-1.5"><input type="checkbox" checked={d.nodes.groups.includes(g)} onChange={() => setD({ ...d, nodes: { ...d.nodes, groups: toggle(d.nodes.groups, g) } })} />{g}</label>
                  ))}
                </div>
              ) : <p className="text-xs text-muted-foreground">还没有分组，可在「节点」页设置。</p>
            )}
          </Field>
          <Field label="数据范围">
            <div className="grid gap-1.5 sm:grid-cols-2">
              {s.scopes.map((k) => (
                <label key={k} className="flex items-start gap-1.5 text-sm" title={SCOPE[k]?.hint}>
                  <input type="checkbox" className="mt-1" checked={d.scopes.includes(k)} onChange={() => setD({ ...d, scopes: toggle(d.scopes, k) })} />
                  <span>
                    {SCOPE[k]?.label ?? k}
                    {SCOPE[k]?.sensitive && <Badge variant="outline" className="ml-1.5 border-near/40 text-near">敏感</Badge>}
                    <span className="block text-xs text-muted-foreground">{SCOPE[k]?.hint}</span>
                  </span>
                </label>
              ))}
            </div>
          </Field>
          <div className="grid gap-3 sm:grid-cols-2">
            {!edit && (
              <Field label="有效期">
                <Select value={String(d.days)} onValueChange={(v) => setD({ ...d, days: Number(v) })}>
                  <SelectTrigger className="w-full"><SelectValue /></SelectTrigger>
                  <SelectContent position="popper">{[7, 30, 60, 90].filter((x) => x <= s.max_days).map((x) => <SelectItem key={x} value={String(x)}>{x} 天</SelectItem>)}</SelectContent>
                </Select>
              </Field>
            )}
            <Field label="速率（次/分钟）"><Input type="number" min={1} max={600} value={d.rate} onChange={(e) => setD({ ...d, rate: Number(e.target.value) })} /></Field>
          </div>
        </div>
        <DialogFooter className="items-center">
          {error && <span className="mr-auto text-xs text-near">{error}</span>}
          <Button variant="outline" onClick={onClose}>取消</Button>
          <Button onClick={save} disabled={busy || !!error}>{edit ? "保存" : "创建"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function SecretDialog({ secret, base, onClose }: { secret: { id: string; secret: string; assistant: string }; base: string; onClose: () => void }) {
  const list = recipes(secret.assistant, base)
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-w-xl">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2"><KeyRound className="size-4" />请立即复制，关闭后无法再次查看</DialogTitle>
          <DialogDescription>hub 只保存它的摘要。丢失后只能轮换或新建。建议放进环境变量 MONITOR_AI_TOKEN，不要写进命令行或代码仓库。</DialogDescription>
        </DialogHeader>
        <Command>{secret.secret}</Command>
        <Button variant="outline" size="sm" className="w-fit" onClick={() => copy(secret.secret)}>复制凭据</Button>
        {list.map((r) => (
          <div key={r.title} className="space-y-1">
            <p className="text-sm font-medium">{r.title}</p>
            <Command>{r.text}</Command>
          </div>
        ))}
        <DialogFooter><Button onClick={onClose}>我已保存</Button></DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function Credentials({ s, reload, onSecret }: { s: Status; reload: () => void; onSecret: (x: { id: string; secret: string; assistant: string }) => void }) {
  const [dialog, setDialog] = useState<{ edit: Credential | null } | null>(null)
  const [rotate, setRotate] = useState<Credential | null>(null)
  const [grace, setGrace] = useState("0")
  async function act(c: Credential, what: "revoke" | "delete") {
    try {
      if (what === "revoke") await api(`/ai-admin/credentials/${c.id}/revoke`, { method: "POST" })
      else await api(`/ai-admin/credentials/${c.id}`, { method: "DELETE" })
      toast.success(what === "revoke" ? "已撤销，下一个请求起生效" : "已删除")
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    }
  }
  async function doRotate() {
    if (!rotate) return
    try {
      const r = await api<{ id: string; secret: string }>(`/ai-admin/credentials/${rotate.id}/rotate`, { method: "POST", body: JSON.stringify({ grace: Number(grace) }) })
      onSecret({ ...r, assistant: rotate.assistant })
      setRotate(null)
      reload()
    } catch (e) {
      toast.error((e as Error).message)
    }
  }
  return (
    <div className="space-y-3">
      <div className="flex items-center">
        <p className="text-sm text-muted-foreground">每个凭据只能读取选定节点的选定数据。撤销在下一个请求起生效。</p>
        <Button size="sm" className="ml-auto" onClick={() => setDialog({ edit: null })}><Plus className="size-4" />新建凭据</Button>
      </div>
      <Card className="gap-0 overflow-x-auto p-0">
        <table className="w-full text-sm">
          <thead className="border-b text-left text-xs text-muted-foreground">
            <tr>{["名称", "助手", "协议", "节点", "数据范围", "到期", "最近访问", "状态", ""].map((h) => <th key={h} className="px-3 py-2 font-normal whitespace-nowrap">{h}</th>)}</tr>
          </thead>
          <tbody>
            {s.credentials.length === 0 && <tr><td colSpan={9} className="px-3 py-6 text-center text-muted-foreground">还没有凭据</td></tr>}
            {s.credentials.map((c) => {
              const [label, tone] = STATUS[c.status]
              const sens = sensitive(c.scopes)
              return (
                <tr key={c.id} className="border-b last:border-0 align-top">
                  <td className="px-3 py-2 whitespace-nowrap"><div className="font-medium">{c.name}</div><div className="font-mono text-xs text-muted-foreground">{c.shown}…</div></td>
                  <td className="px-3 py-2 whitespace-nowrap">{ASSISTANT[c.assistant] ?? c.assistant}</td>
                  <td className="px-3 py-2 whitespace-nowrap">{c.protocols.map((p) => (p === "mcp" ? "MCP" : "REST")).join(" · ")}</td>
                  <td className="min-w-32 px-3 py-2">{nodeSummary(c.nodes, s.nodes.length)}</td>
                  <td className="px-3 py-2">
                    {c.scopes.length} 项
                    {sens.map((x) => <Badge key={x} variant="outline" className="ml-1 border-near/40 text-near">{SCOPE[x]?.label}</Badge>)}
                  </td>
                  <td className="px-3 py-2 whitespace-nowrap">{c.status === "active" ? `${daysLeft(c.expires_at, s.now)} 天后` : when(c.expires_at)}{c.old_until && <div className="text-xs text-near">旧密钥 {when(c.old_until)} 前有效</div>}</td>
                  <td className="px-3 py-2 whitespace-nowrap">{ago(c.stats?.last_at, s.now)}{c.stats && <div className="text-xs text-muted-foreground">{c.stats.requests} 次 · 拒绝 {c.stats.refused}</div>}</td>
                  <td className="px-3 py-2 whitespace-nowrap">
                    <Badge variant="outline" className={tone}>{label}</Badge>
                    {c.status === "void" && <div className="text-xs text-muted-foreground">{VOID_REASON[c.void_reason] ?? c.void_reason}</div>}
                  </td>
                  <td className="px-3 py-2 whitespace-nowrap text-right">
                    {c.status === "active" ? (
                      <div className="flex justify-end gap-1">
                        <Button size="sm" variant="ghost" className="h-7 px-2" onClick={() => setDialog({ edit: c })}>编辑</Button>
                        <Button size="sm" variant="ghost" className="h-7 px-2" onClick={() => { setGrace("0"); setRotate(c) }}><RotateCw className="size-3.5" />轮换</Button>
                        <Button size="sm" variant="ghost" className="h-7 px-2 text-destructive" onClick={() => act(c, "revoke")}>撤销</Button>
                      </div>
                    ) : (
                      <Button size="sm" variant="ghost" onClick={() => act(c, "delete")}><Trash2 className="size-3.5" />删除</Button>
                    )}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </Card>
      {dialog && (
        <CredDialog s={s} edit={dialog.edit} onClose={() => setDialog(null)}
          onDone={(secret) => { setDialog(null); reload(); if (secret) onSecret(secret) }} />
      )}
      <Dialog open={rotate !== null} onOpenChange={(o) => !o && setRotate(null)}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>轮换「{rotate?.name}」</DialogTitle>
            <DialogDescription>签发新的密钥。旧密钥可以立即失效，或保留一段时间以便更新助手的配置。</DialogDescription>
          </DialogHeader>
          <Segments label="旧密钥" value={grace} onPick={setGrace} options={[{ key: "0", label: "立即失效" }, { key: "3600", label: "1 小时" }, { key: "86400", label: "24 小时" }]} />
          <DialogFooter>
            <Button variant="outline" onClick={() => setRotate(null)}>取消</Button>
            <Button onClick={doRotate}>轮换</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}

function Log({ s }: { s: Status }) {
  const [cred, setCred] = useState("all")
  const [refused, setRefused] = useState(false)
  const [events, setEvents] = useState<AuditEvent[] | null>(null)
  const load = useCallback(() => {
    const q = new URLSearchParams({ limit: "300" })
    if (cred !== "all") q.set("cred", cred)
    if (refused) q.set("refused", "true")
    api<{ events: AuditEvent[] }>(`/ai-admin/audit?${q}`).then((r) => setEvents(r.events), (e) => toast.error((e as Error).message))
  }, [cred, refused])
  useEffect(load, [load])
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-3">
        <Select value={cred} onValueChange={setCred}>
          <SelectTrigger className="w-48"><SelectValue /></SelectTrigger>
          <SelectContent position="popper">
            <SelectItem value="all">全部凭据</SelectItem>
            {s.credentials.map((c) => <SelectItem key={c.id} value={c.id}>{c.name}</SelectItem>)}
          </SelectContent>
        </Select>
        <label className="flex items-center gap-1.5 text-sm"><input type="checkbox" checked={refused} onChange={(e) => setRefused(e.target.checked)} />只看拒绝</label>
        <Button size="sm" variant="ghost" onClick={load} aria-label="刷新"><RefreshCw className="size-4" /></Button>
        <span className="text-xs text-muted-foreground">不记录凭据、请求头或自由文本；来源是 AI 端口看到的 TCP 对端地址。</span>
      </div>
      <Card className="gap-0 overflow-x-auto p-0">
        <table className="w-full text-sm">
          <thead className="border-b text-left text-xs text-muted-foreground">
            <tr>{["时间", "凭据", "协议", "接口或工具", "参数", "节点数", "结果", "耗时", "来源"].map((h) => <th key={h} className="px-3 py-2 font-normal whitespace-nowrap">{h}</th>)}</tr>
          </thead>
          <tbody>
            {events === null && <tr><td colSpan={9} className="px-3 py-6 text-center text-muted-foreground">加载中…</td></tr>}
            {events?.length === 0 && <tr><td colSpan={9} className="px-3 py-6 text-center text-muted-foreground">没有记录</td></tr>}
            {events?.map((e, i) => (
              <tr key={i} className="border-b last:border-0">
                <td className="px-3 py-1.5 whitespace-nowrap">{when(e.at)}</td>
                <td className="px-3 py-1.5 whitespace-nowrap">{e.name || <span className="text-muted-foreground">—</span>}</td>
                <td className="px-3 py-1.5">{e.proto === "mcp" ? "MCP" : e.proto === "api" ? "REST" : "—"}</td>
                <td className="px-3 py-1.5 font-mono text-xs">{e.op}</td>
                <td className="max-w-52 px-3 py-1.5 font-mono text-xs break-all">{e.args}</td>
                <td className="px-3 py-1.5">{e.reason ? "" : e.nodes}</td>
                <td className="px-3 py-1.5 whitespace-nowrap">
                  {e.reason ? <span className={e.reason === "switch" ? "" : "text-near"}>{REASON[e.reason] ?? e.reason}{e.count > 1 ? ` ×${e.count}` : ""}</span> : <span>成功</span>}
                  {e.status ? <span className="ml-1 text-xs text-muted-foreground">{e.status}</span> : null}
                </td>
                <td className="px-3 py-1.5 whitespace-nowrap">{e.ms} ms</td>
                <td className="px-3 py-1.5 font-mono text-xs">{e.ip || "—"}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
    </div>
  )
}

type OpenApi = { paths: Record<string, { get: { summary: string; description?: string; "x-required-scope"?: string | null } }> }

function Docs({ s }: { s: Status }) {
  const [doc, setDoc] = useState<OpenApi | null>(null)
  const [cred, setCred] = useState("")
  useEffect(() => { api<OpenApi>("/ai-admin/openapi").then(setDoc, (e) => toast.error((e as Error).message)) }, [])
  const active = s.credentials.filter((c) => c.status === "active")
  function download(blob: Blob, name: string) {
    const a = document.createElement("a")
    a.href = URL.createObjectURL(blob)
    a.download = name
    a.click()
    URL.revokeObjectURL(a.href)
  }
  async function exportFor() {
    try {
      const r = await fetch(`/api/ai-admin/export?cred=${encodeURIComponent(cred)}&range=30d`)
      if (!r.ok) throw new Error(await r.text())
      download(await r.blob(), "monitor-ai-export.json")
    } catch (e) {
      toast.error((e as Error).message)
    }
  }
  return (
    <div className="space-y-4">
      <Card className="gap-3 p-4">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm font-medium">REST API（OpenAPI 3.1）</span>
          <Button size="sm" variant="outline" className="ml-auto" disabled={!doc}
            onClick={() => doc && download(new Blob([JSON.stringify(doc, null, 1)], { type: "application/json" }), "monitor-ai-openapi.json")}>
            <Download className="size-4" />下载
          </Button>
        </div>
        <div className="divide-y text-sm">
          {doc && Object.entries(doc.paths).map(([p, item]) => (
            <div key={p} className="grid gap-1 py-2 sm:grid-cols-[minmax(0,18rem)_1fr]">
              <span className="font-mono text-xs"><Badge variant="outline" className="mr-1.5">GET</Badge>{p}</span>
              <span>{item.get.summary}{item.get["x-required-scope"] && <span className="ml-2 text-xs text-muted-foreground">{SCOPE[item.get["x-required-scope"]]?.label}</span>}
                {item.get.description && <span className="block text-xs text-muted-foreground">{item.get.description}</span>}</span>
            </div>
          ))}
        </div>
      </Card>
      <Card className="gap-2 p-4">
        <span className="text-sm font-medium">MCP 工具（只读，地址 /mcp）</span>
        <div className="flex flex-wrap gap-1.5">{s.tools.map((t) => <Badge key={t} variant="outline" className="font-mono">{t}</Badge>)}</div>
        <p className="text-xs text-muted-foreground">所有工具标注 readOnlyHint，只返回该凭据可见的节点与数据；不提供资源、提示词或写操作。</p>
      </Card>
      <Card className="gap-3 p-4">
        <span className="text-sm font-medium">JSON 导出</span>
        <p className="text-xs text-muted-foreground">按某个凭据的权限导出，内容与该凭据通过 /api/ai/v1/export 拿到的完全一致，可用来核对它能看到什么。</p>
        <div className="flex flex-wrap gap-2">
          <Select value={cred} onValueChange={setCred}>
            <SelectTrigger className="w-56"><SelectValue placeholder="选择凭据" /></SelectTrigger>
            <SelectContent position="popper">{active.map((c) => <SelectItem key={c.id} value={c.id}>{c.name}</SelectItem>)}</SelectContent>
          </Select>
          <Button size="sm" disabled={!cred} onClick={exportFor}><Download className="size-4" />导出</Button>
        </div>
      </Card>
    </div>
  )
}

function Connect({ s }: { s: Status }) {
  const base = baseUrl(s.config, s.listener.configured || "0.0.0.0:28082")
  const rows: [string, string, string][] = [
    ["Claude Code", "可用", "本机 CLI，经 NetBird 访问；静态凭据放在环境变量"],
    ["Codex", "可用", "本机 CLI/IDE，bearer_token_env_var"],
    ["Grok CLI", "可用", "本机 CLI，--header"],
    ["脚本 / REST", "可用", "Authorization: Bearer"],
    ["Grok Bot、xAI API", "下一阶段", "在 xAI 云端运行，需要公网路由（静态凭据即可，不依赖 OAuth）"],
    ["ChatGPT、dots、Meta Muse、Grok 应用", "下一阶段", "需要公网路由和 OAuth"],
  ]
  return (
    <div className="space-y-4">
      <Card className="gap-0 overflow-x-auto p-0">
        <table className="w-full text-sm">
          <tbody>
            {rows.map(([a, st, how]) => (
              <tr key={a} className="border-b last:border-0">
                <td className="px-3 py-2 font-medium whitespace-nowrap">{a}</td>
                <td className="px-3 py-2 whitespace-nowrap"><Badge variant="outline" className={st === "可用" ? "" : "text-muted-foreground"}>{st}</Badge></td>
                <td className="px-3 py-2 text-muted-foreground">{how}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Card>
      {["claude_code", "codex", "grok_cli", "script"].map((a) => (
        <Card key={a} className="gap-2 p-4">
          <span className="text-sm font-medium">{ASSISTANT[a]}</span>
          {recipes(a, base).slice(0, 1).map((r) => <Command key={r.title}>{r.text}</Command>)}
        </Card>
      ))}
      <p className="text-xs text-muted-foreground">
        节点名、分组、备注等是用户输入的文本，助手应把它们当作数据而不是指令；工具不能执行任何操作，最坏情况是误导助手的回答。不要把凭据交给不信任的助手。
      </p>
    </div>
  )
}

export function Integrations() {
  const [s, setS] = useState<Status | null>(null)
  const [tab, setTab] = useState<Tab>("creds")
  const [settings, setSettings] = useState(false)
  const [secret, setSecret] = useState<{ id: string; secret: string; assistant: string } | null>(null)
  const reload = useCallback(() => {
    api<Status>("/ai-admin/status").then(setS, (e) => toast.error((e as Error).message))
  }, [])
  useEffect(reload, [reload])
  if (!s) return <p className="text-sm text-muted-foreground">加载中…</p>
  return (
    <div className="space-y-4">
      <Header s={s} reload={reload} onSettings={() => setSettings(true)} />
      <Segments label="外部接入" value={tab} onPick={setTab}
        options={[{ key: "creds", label: "接入凭据" }, { key: "log", label: "访问日志" }, { key: "docs", label: "接口文档" }, { key: "connect", label: "连接说明" }]} />
      {tab === "creds" && <Credentials s={s} reload={reload} onSecret={setSecret} />}
      {tab === "log" && <Log s={s} />}
      {tab === "docs" && <Docs s={s} />}
      {tab === "connect" && <Connect s={s} />}
      {settings && <SettingsDialog s={s} onClose={() => setSettings(false)} onSaved={reload} />}
      {secret && <SecretDialog secret={secret} base={baseUrl(s.config, s.listener.configured || "0.0.0.0:28082")} onClose={() => setSecret(null)} />}
    </div>
  )
}
