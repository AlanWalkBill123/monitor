// Enhanced fork: 巡检报告. The daily and weekly reports the hub builds and
// sends (src/inspect.rs), the anomalies it is following, what was delivered,
// and the settings. A preview builds a report without keeping or sending it.
import { useCallback, useEffect, useState } from "react"
import { CircleAlert, Eye, RefreshCw, Send, SlidersHorizontal } from "lucide-react"
import { toast } from "sonner"

import { Field, SwitchRow } from "@/components/common"
import { offsetLabel } from "@/components/HeatGrid"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

import { api } from "@/lib/api"

type Sections = string[]
type Config = {
  daily: { enabled: boolean; time: string; sections: Sections; only_issues: boolean }
  weekly: { enabled: boolean; weekday: number; time: string; sections: Sections }
  alerts: {
    enabled: boolean; cpu: boolean; mem: boolean; disk: boolean; net_fail: boolean; net_latency: boolean; net_spikes: boolean
    confirm: number; recover: number; cooldown_hours: number; recovery_notice: boolean; remind_hours: number
  }
  retention: { daily_days: number; weekly_weeks: number; alert_days: number }
  links: boolean
  channels: Record<Route, string[]>
  retry: boolean
}
type Route = "daily" | "weekly" | "alerts" | "recovery" | "exposure"
type Summary = { id: string; kind: string; trigger: string; generated_at: number; from: number; to: number; title: string; status: string; issues: number; obligations: number; took_ms: number }
type Retried = { at: number; ok: boolean; definite: boolean; error: string }
type Delivery = { id: string; channel: string; ok: boolean; definite: boolean; attempts: number; error: string; at: number; retry_at: number | null; retry: Retried | null }
type Report = Summary & {
  sections: { key: string; title: string; lines: string[]; issues: number; obligations: number }[]
  message: string; messages?: Record<string, string>; delivery: Delivery[]; zone: string
  previous?: { at: number; status: string; delivery: Delivery[] }[]; error?: string
}
type Alert = { state: string; streak: number; since: number; notified: number; value: string; node: number; label: string }
type Event = { at: number; kind: string; id: string; label: string; value: string; delivery: string; deliveries?: Delivery[] }
type Pending = { due: number; channel: string; title: string; report: string | null; events: number }
type Overview = {
  config: Config; defaults: Config; schedule: { daily_last: string | null; weekly_last: string | null; eval_last: number }
  zone: Zone; channels: string[]; reports: Summary[]; alerts: Record<string, Alert>; log: Event[]; retries: Pending[]
}

const CHANNEL: Record<string, string> = { telegram: "Telegram", webhook: "Webhook（如企业微信）" }
const ROUTES: [Route, string][] = [["daily", "每日报告"], ["weekly", "每周报告"], ["alerts", "异常告警和提醒"], ["recovery", "恢复通知"], ["exposure", "暴露面变化"]]
// Each channel's limit, as the hub cuts the text: Telegram counts UTF-16
// units up to 4096, the webhook is held to 1,900 bytes for WeCom's 2,048.
const units = (s: string) => s.length
const bytes = (s: string) => new TextEncoder().encode(s).length

const SECTION_LABEL: Record<string, string> = { status: "节点状态", resource: "资源", network: "网络", obligations: "续费与收款", finance: "费用", actions: "建议关注" }
const STATUS: Record<string, [string, string]> = {
  sent: ["已送达", "text-emerald-600 dark:text-emerald-400 border-emerald-600/40"],
  partial: ["部分送达", "text-near border-near/40"],
  failed: ["发送失败", "text-destructive border-destructive/40"],
  uncertain: ["结果不确定", "text-near border-near/40"],
  retrying: ["等待重试", "text-near border-near/40"],
  build_failed: ["生成失败", "text-destructive border-destructive/40"],
  no_channel: ["未配置渠道", "text-near border-near/40"],
  quiet: ["无异常未发送", "text-muted-foreground"],
  not_sent: ["未发送", "text-muted-foreground"],
  suppressed: ["冷却中未通知", "text-muted-foreground"],
  off: ["未通知", "text-muted-foreground"],
}
const KIND: Record<string, string> = { daily: "每日", weekly: "每周" }
const TRIGGER: Record<string, string> = { schedule: "定时", manual: "手动保存", test: "测试发送" }
const EVENT: Record<string, string> = { active: "出现", recovered: "恢复", reminder: "仍未恢复", closed: "停止评估" }
const WEEKDAYS = ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
// Times read in the hub's zone, as the reports are cut, not the browser's.
// A named zone is followed through daylight saving; the system zone, whose
// name the hub may not know, by its current offset.
type Zone = { name: string; offset: number }
function at(z: Zone, ts: number, opts: Intl.DateTimeFormatOptions) {
  try {
    if (z.name) return new Date(ts * 1000).toLocaleString("zh-CN", { ...opts, hour12: false, timeZone: z.name })
  } catch {
    // An unknown zone name: fall back to the offset.
  }
  return new Date((ts + z.offset) * 1000).toLocaleString("zh-CN", { ...opts, hour12: false, timeZone: "UTC" })
}
const time = (z: Zone, ts: number) => at(z, ts, { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" })
const day = (z: Zone, ts: number) => at(z, ts, { month: "2-digit", day: "2-digit" })

function StatusBadge({ s }: { s: string }) {
  const [label, tone] = STATUS[s] ?? [s, ""]
  return <Badge variant="outline" className={tone}>{label}</Badge>
}

// One channel's outcome in words: the first attempt, then the automatic retry.
function outcome(d: Delivery, z: Zone) {
  const first = d.ok ? "已送达" : d.definite ? `失败（${d.error || "未知原因"}）` : `结果不确定（${d.error || "没有收到答复"}，不自动重试）`
  const again = d.retry
    ? `；${time(z, d.retry.at)} 自动重试${d.retry.ok ? "成功" : `失败（${d.retry.error || "未知原因"}）`}`
    : d.retry_at ? `；将在 ${time(z, d.retry_at)} 自动重试一次` : ""
  return `${CHANNEL[d.id] ?? d.channel}：${first}${again}`
}

export function Inspect() {
  const [data, setData] = useState<Overview | null>(null)
  const [error, setError] = useState("")
  const [open, setOpen] = useState<Report | null>(null)
  const [preview, setPreview] = useState<Report | null>(null)
  const [busy, setBusy] = useState<string>("")
  const [settings, setSettings] = useState(false)
  const reload = useCallback(() => {
    api<Overview>("/inspect").then((d) => { setData(d); setError("") }, (e: Error) => setError(e.message))
  }, [])
  useEffect(reload, [reload])

  async function run(kind: string, send = false, keep = false) {
    setBusy(`${kind}-${send}-${keep}`)
    try {
      const r = await api<{ report: Report }>("/inspect/run", { method: "POST", body: JSON.stringify({ kind, send, keep }) })
      if (send) toast.success(`已发送测试报告：${STATUS[r.report.status]?.[0] ?? r.report.status}`)
      else if (keep) toast.success("已保存到历史，未发送")
      setPreview(send || keep ? null : r.report)
      if (send || keep) reload()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy("")
    }
  }
  async function show(id: string) {
    try {
      setOpen(await api<Report>(`/inspect/reports/${id}`))
    } catch (e) {
      toast.error((e as Error).message)
    }
  }

  if (!data) {
    return error
      ? <Card className="flex-row flex-wrap items-center gap-2 p-4 text-sm"><CircleAlert className="size-4 text-destructive" /><span className="text-destructive">{error}</span><Button size="sm" variant="outline" className="ml-auto" onClick={reload}><RefreshCw /> 重试</Button></Card>
      : <p className="text-sm text-muted-foreground">加载中…</p>
  }
  const z = data.zone
  const c = data.config
  const open_ = Object.entries(data.alerts)
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h1 className="text-lg font-semibold">巡检报告</h1>
        <div className="flex flex-wrap gap-2">
          <Button variant="outline" size="sm" onClick={() => run("daily")} disabled={!!busy}><Eye /> 预览每日</Button>
          <Button variant="outline" size="sm" onClick={() => run("weekly")} disabled={!!busy}><Eye /> 预览每周</Button>
          <Button variant="outline" size="sm" onClick={() => setSettings(true)}><SlidersHorizontal /> 设置</Button>
        </div>
      </div>

      <div className="grid gap-3 sm:grid-cols-3">
        <Card className="gap-1 p-4">
          <div className="text-xs text-muted-foreground">每日巡检</div>
          <div className="font-semibold">{c.daily.enabled ? `每天 ${c.daily.time}` : "未开启"}</div>
          <div className="text-xs text-muted-foreground">{c.daily.enabled && (c.daily.only_issues ? "无异常和待办时不发送" : "每天都发送")}{data.schedule.daily_last && ` · 上次 ${data.schedule.daily_last}`}</div>
        </Card>
        <Card className="gap-1 p-4">
          <div className="text-xs text-muted-foreground">每周报告</div>
          <div className="font-semibold">{c.weekly.enabled ? `每${WEEKDAYS[c.weekly.weekday - 1]} ${c.weekly.time}` : "未开启"}</div>
          <div className="text-xs text-muted-foreground">统计上一个完整的周一到周日{data.schedule.weekly_last && ` · 上次 ${data.schedule.weekly_last}`}</div>
        </Card>
        <Card className="gap-1 p-4">
          <div className="text-xs text-muted-foreground">异常告警</div>
          <div className="font-semibold">{c.alerts.enabled ? `开启 · ${open_.filter(([, a]) => a.state === "active").length} 项进行中` : "未开启"}</div>
          <div className="text-xs text-muted-foreground">{c.alerts.enabled ? `每 15 分钟评估最近 1 小时，连续 ${c.alerts.confirm} 次才通知` : "开启后每 15 分钟评估一次"}</div>
        </Card>
      </div>
      <p className="text-xs text-muted-foreground">
        时区：{data.zone.name || "hub 系统时区"}（当前 {offsetLabel(data.zone.offset)}，在「设置 → 时区」修改）。
        {data.channels.length > 0
          ? <>已配置的通知渠道：{data.channels.map((x) => CHANNEL[x] ?? x).join("、")}。{ROUTES.map(([k, l]) => `${l} → ${c.channels[k].length ? c.channels[k].map((x) => (CHANNEL[x] ?? x).replace(/（.*）/, "")).join("、") : "不发送"}`).join("；")}。</>
          : <span className="text-near">还没有配置通知渠道：报告会生成并保存，但不会发送。</span>}
        {ROUTES.some(([k]) => c.channels[k].some((x) => !data.channels.includes(x))) && <span className="text-near"> 有选中的渠道尚未在「通知」里配置，会被跳过。</span>}
        所有自动报告和告警默认关闭。
      </p>

      <Card className="gap-0 p-0">
        <div className="border-b px-5 py-3 font-semibold">进行中的异常</div>
        {open_.length === 0 ? <p className="px-5 py-4 text-sm text-muted-foreground">没有进行中的异常</p> : (
          <ul className="divide-y">
            {open_.map(([id, a]) => (
              <li key={id} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-5 py-2.5 text-sm">
                <Badge variant="outline" className={a.state === "active" ? "text-over border-over/40" : "text-muted-foreground"}>{a.state === "active" ? "进行中" : `待确认 ${a.streak}/${c.alerts.confirm}`}</Badge>
                <span className="font-medium">{a.label}</span>
                <span className="text-muted-foreground">{a.value}</span>
                <span className="ml-auto text-xs text-muted-foreground">自 {time(z, a.since)}</span>
                <a className="text-xs underline-offset-2 hover:underline" href={id.startsWith("net:") ? "/admin/network" : "/admin/analysis"}>查看分析</a>
              </li>
            ))}
          </ul>
        )}
      </Card>

      {data.retries.length > 0 && (
        <Card className="gap-0 p-0">
          <div className="border-b px-5 py-3 font-semibold">等待自动重试</div>
          <ul className="divide-y">
            {data.retries.map((r, i) => (
              <li key={i} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-5 py-2 text-sm">
                <span className="tnum w-28 text-muted-foreground">{time(z, r.due)}</span>
                <Badge variant="outline">{CHANNEL[r.channel] ?? r.channel}</Badge>
                <span className="min-w-0 flex-1 truncate">{r.title}</span>
                <span className="text-xs text-muted-foreground">{r.report ? "报告" : `告警 ${r.events} 项`} · 只重试一次</span>
              </li>
            ))}
          </ul>
        </Card>
      )}

      <Card className="gap-0 p-0">
        <div className="border-b px-5 py-3 font-semibold">报告历史</div>
        {data.reports.length === 0 ? <p className="px-5 py-4 text-sm text-muted-foreground">还没有报告。开启每日或每周报告后，这里保留最近的快照；也可以先点「预览」看看内容。</p> : (
          <ul className="divide-y">
            {data.reports.map((r) => (
              <li key={r.id}>
                <button type="button" onClick={() => show(r.id)} className="flex w-full flex-wrap items-center gap-x-3 gap-y-1 px-5 py-2.5 text-left text-sm hover:bg-muted/40">
                  <span className="tnum w-28 text-muted-foreground">{time(z, r.generated_at)}</span>
                  <Badge variant="secondary">{KIND[r.kind] ?? r.kind}</Badge>
                  <span className="text-xs text-muted-foreground">{TRIGGER[r.trigger] ?? r.trigger}</span>
                  <span className="min-w-0 flex-1 truncate">{r.title}</span>
                  <span className="tnum text-xs text-muted-foreground">关注 {r.issues} · 待办 {r.obligations} · {day(z, r.from)}–{day(z, r.to - 1)}</span>
                  <StatusBadge s={r.status} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </Card>

      <Card className="gap-0 p-0">
        <div className="border-b px-5 py-3 font-semibold">告警记录</div>
        {data.log.length === 0 ? <p className="px-5 py-4 text-sm text-muted-foreground">还没有告警记录</p> : (
          <ul className="divide-y">
            {data.log.slice(0, 50).map((e, i) => (
              <li key={`${e.at}-${i}`} className="flex flex-wrap items-center gap-x-3 gap-y-1 px-5 py-2 text-sm">
                <span className="tnum w-28 text-muted-foreground">{time(z, e.at)}</span>
                <Badge variant="outline" className={e.kind === "recovered" ? "text-emerald-600 dark:text-emerald-400" : e.kind === "closed" ? "text-muted-foreground" : "text-over"}>{EVENT[e.kind] ?? e.kind}</Badge>
                <span className="min-w-0 flex-1 truncate">{e.label} · <span className="text-muted-foreground">{e.value}</span></span>
                {e.delivery && <span title={(e.deliveries ?? []).map((d) => outcome(d, z)).join("\n")}><StatusBadge s={e.delivery} /></span>}
                {e.delivery !== "sent" && (e.deliveries ?? []).length > 0 && (
                  <span className="basis-full pl-31 text-xs text-muted-foreground">{(e.deliveries ?? []).map((d) => outcome(d, z)).join("；")}</span>
                )}
              </li>
            ))}
          </ul>
        )}
      </Card>

      {preview && (
        <ReportDialog
          r={preview}
          z={z}
          title="预览（未保存，未发送）"
          onClose={() => setPreview(null)}
          actions={
            <>
              <Button variant="outline" onClick={() => run(preview.kind, false, true)} disabled={!!busy}>保存到历史</Button>
              <Button onClick={() => run(preview.kind, true)} disabled={!!busy || !data.channels.length} title={data.channels.length ? `发往：${c.channels[preview.kind as Route].map((x) => CHANNEL[x] ?? x).join("、") || "无（未选渠道）"}` : "先在「通知」里配置渠道"}><Send /> 发送测试</Button>
            </>
          }
        />
      )}
      {open && (
        <ReportDialog
          r={open}
          z={z}
          title={`${KIND[open.kind] ?? open.kind}报告快照 · ${TRIGGER[open.trigger] ?? open.trigger}`}
          onClose={() => setOpen(null)}
          actions={
            <Button variant="outline" disabled={!!busy || !data.channels.length || open.status === "build_failed"} onClick={async () => {
              setBusy("resend")
              try {
                const r = await api<{ report: Report }>(`/inspect/reports/${open.id}/send`, { method: "POST" })
                setOpen(r.report)
                toast.success(`已重新发送：${STATUS[r.report.status]?.[0] ?? r.report.status}`)
                reload()
              } catch (e) {
                toast.error((e as Error).message)
              } finally {
                setBusy("")
              }
            }}><Send /> 重新发送</Button>
          }
        />
      )}
      {settings && <SettingsDialog c={c} defaults={data.defaults} onClose={() => setSettings(false)} onSaved={reload} />}
    </div>
  )
}

function ReportDialog({ r, z, title, onClose, actions }: { r: Report; z: Zone; title: string; onClose: () => void; actions: React.ReactNode }) {
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{r.title}</DialogTitle>
          <DialogDescription>
            {title} · 统计 {time(z, r.from)} 至 {time(z, r.to)}（{r.zone}，均为 hub 时区）· 生成于 {time(z, r.generated_at)}，用时 {r.took_ms} ms。
            这是当时的快照，不会随数据重新计算。
          </DialogDescription>
        </DialogHeader>
        <div className="space-y-3 text-sm">
          {r.status === "build_failed" && (
            <p className="rounded-lg border border-destructive/40 p-3 text-destructive">报告没有生成成功（与发送无关）：{r.error || "未知原因"}</p>
          )}
          {r.sections.map((s) => (
            <section key={s.key} className="rounded-lg border p-3">
              <h4 className="mb-1 font-medium">{s.title}{s.issues > 0 && <span className="ml-2 text-xs text-near">关注 {s.issues}</span>}</h4>
              <ul className="space-y-0.5">{s.lines.map((l, i) => <li key={i} className="whitespace-pre-wrap">{l}</li>)}</ul>
            </section>
          ))}
          {r.status !== "build_failed" && Object.entries(r.messages ?? { webhook: r.message }).map(([id, m]) => (
            <details key={id} className="rounded-lg border p-3">
              <summary className="cursor-pointer text-xs text-muted-foreground">
                {CHANNEL[id] ?? id} 收到的文本（{id === "telegram" ? `${units(m)} / 4096 字符` : `${bytes(m)} / 2048 字节`}，纯文本）
              </summary>
              <pre className="mt-2 text-xs whitespace-pre-wrap">{r.title}{"\n"}{m}</pre>
            </details>
          ))}
          {r.delivery.length > 0 && (
            <div className="space-y-1 text-xs">
              {r.delivery.map((d, i) => <p key={i}>{outcome(d, z)}，首次发送尝试 {d.attempts} 次</p>)}
              <p className="text-muted-foreground">「已送达」表示对方服务返回成功。明确失败（被拒绝、连不上）会在 15 分钟后自动重试一次，只重试失败的渠道；超时等结果不确定的不自动重试，以免重复。</p>
            </div>
          )}
          {(r.previous ?? []).length > 0 && (
            <div className="space-y-1 text-xs text-muted-foreground">
              <p>之前的发送：</p>
              {(r.previous ?? []).map((p, i) => <p key={i}>{time(z, p.at)} · {STATUS[p.status]?.[0] ?? p.status} · {p.delivery.map((d) => outcome(d, z)).join("；")}</p>)}
            </div>
          )}
          <p className="text-xs text-muted-foreground">详细数据：<a className="underline" href="/admin/analysis">资源分析</a> · <a className="underline" href="/admin/network">网络分析</a> · <a className="underline" href="/admin/assets">资产管理</a></p>
        </div>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose}>关闭</Button>
          {actions}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

function SettingsDialog({ c: initial, defaults, onClose, onSaved }: { c: Config; defaults: Config; onClose: () => void; onSaved: () => void }) {
  const [c, setC] = useState<Config>(initial)
  const [busy, setBusy] = useState(false)
  const toggle = (list: string[], s: string) => (list.includes(s) ? list.filter((x) => x !== s) : [...list, s])
  async function save() {
    setBusy(true)
    try {
      await api("/inspect/config", { method: "PUT", body: JSON.stringify(c) })
      toast.success("已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  const num = (v: number, set: (n: number) => void, label: string, hint?: string) => (
    <Field label={label} hint={hint}><Input type="number" min="0" value={String(v)} onChange={(e) => set(Math.max(0, Math.round(Number(e.target.value) || 0)))} /></Field>
  )
  const chips = (all: string[], on: string[], set: (v: string[]) => void) => (
    <div className="flex flex-wrap gap-1.5">
      {all.map((s) => (
        <button key={s} type="button" aria-pressed={on.includes(s)} onClick={() => set(toggle(on, s))}
          className={`rounded-full border px-2.5 py-0.5 text-xs ${on.includes(s) ? "border-foreground bg-foreground text-background" : "text-foreground/70 hover:text-foreground"}`}>
          {SECTION_LABEL[s]}
        </button>
      ))}
    </div>
  )
  const a = c.alerts
  const setA = (p: Partial<Config["alerts"]>) => setC({ ...c, alerts: { ...a, ...p } })
  return (
    <Dialog open onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>巡检设置</DialogTitle>
          <DialogDescription>阈值沿用「资源分析」和「网络分析」的评估设置。全部默认关闭；只发往「通知」里配置的渠道。</DialogDescription>
        </DialogHeader>
        <div className="space-y-5">
          <section className="space-y-2 rounded-lg border p-3">
            <SwitchRow label="每日巡检报告" hint="统计前一个完整自然日（hub 时区）" checked={c.daily.enabled} onChange={(v) => setC({ ...c, daily: { ...c.daily, enabled: v } })} />
            <div className="grid grid-cols-2 gap-3">
              <Field label="发送时间"><Input type="time" value={c.daily.time} onChange={(e) => setC({ ...c, daily: { ...c.daily, time: e.target.value } })} /></Field>
            </div>
            {chips(["status", "resource", "network", "obligations", "finance"], c.daily.sections, (v) => setC({ ...c, daily: { ...c.daily, sections: v } }))}
            <SwitchRow label="只在有异常或待办时发送" checked={c.daily.only_issues} onChange={(v) => setC({ ...c, daily: { ...c.daily, only_issues: v } })} />
          </section>
          <section className="space-y-2 rounded-lg border p-3">
            <SwitchRow label="每周运行报告" hint="统计上一个完整的周一到周日" checked={c.weekly.enabled} onChange={(v) => setC({ ...c, weekly: { ...c.weekly, enabled: v } })} />
            <div className="grid grid-cols-2 gap-3">
              <Field label="星期">
                <Select value={String(c.weekly.weekday)} onValueChange={(v) => setC({ ...c, weekly: { ...c.weekly, weekday: Number(v) } })}>
                  <SelectTrigger className="w-full"><SelectValue /></SelectTrigger>
                  <SelectContent position="popper">{WEEKDAYS.map((w, i) => <SelectItem key={w} value={String(i + 1)}>{w}</SelectItem>)}</SelectContent>
                </Select>
              </Field>
              <Field label="发送时间"><Input type="time" value={c.weekly.time} onChange={(e) => setC({ ...c, weekly: { ...c.weekly, time: e.target.value } })} /></Field>
            </div>
            {chips(["finance", "resource", "network", "actions"], c.weekly.sections, (v) => setC({ ...c, weekly: { ...c.weekly, sections: v } }))}
          </section>
          <section className="space-y-2 rounded-lg border p-3">
            <SwitchRow label="持续异常告警" hint="每 15 分钟评估最近 1 小时（分析页面看的是 24 小时到 90 天，所以两边结论可能不同）；离线、无数据时暂停判断，不算恢复。离线、流量和到期提醒仍由原有通知负责" checked={a.enabled} onChange={(v) => setA({ enabled: v })} />
            <div className="flex flex-wrap gap-x-4 gap-y-1 text-sm">
              {([["cpu", "CPU"], ["mem", "内存"], ["disk", "磁盘"], ["net_fail", "连接失败"], ["net_latency", "延迟升高"], ["net_spikes", "延迟尖峰"]] as const).map(([k, l]) => (
                <label key={k} className="flex items-center gap-1.5"><input type="checkbox" className="size-4 accent-foreground" checked={a[k]} onChange={(e) => setA({ [k]: e.target.checked })} />{l}</label>
              ))}
            </div>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
              {num(a.confirm, (n) => setA({ confirm: n }), "连续异常次数", "每次 15 分钟")}
              {num(a.recover, (n) => setA({ recover: n }), "连续正常次数", "才算恢复")}
              {num(a.cooldown_hours, (n) => setA({ cooldown_hours: n }), "冷却（小时）", "恢复后再出现不重复通知")}
              {num(a.remind_hours, (n) => setA({ remind_hours: n }), "未恢复提醒（小时）", "0 为不提醒")}
            </div>
            <SwitchRow label="恢复时通知" checked={a.recovery_notice} onChange={(v) => setA({ recovery_notice: v })} />
          </section>
          <section className="space-y-2 rounded-lg border p-3">
            <h3 className="text-sm font-medium">通知渠道</h3>
            <p className="text-xs text-muted-foreground">从「通知」里已配置的渠道中选择，随时可改，不影响离线、流量、到期和收款通知。都发纯文本：Telegram 不使用 Markdown/HTML，Webhook 按原有请求体模板发送。</p>
            <div className="grid grid-cols-[1fr_auto_auto] items-center gap-x-4 gap-y-1.5 text-sm">
              <span />
              {Object.values(CHANNEL).map((l) => <span key={l} className="text-xs text-muted-foreground">{l.replace(/（.*）/, "")}</span>)}
              {ROUTES.map(([k, l]) => (
                <div key={k} className="contents">
                  <span>{l}</span>
                  {Object.keys(CHANNEL).map((id) => (
                    <input key={id} type="checkbox" aria-label={`${l} 发往 ${CHANNEL[id]}`} className="size-4 justify-self-center accent-foreground"
                      checked={c.channels[k].includes(id)}
                      onChange={() => setC({ ...c, channels: { ...c.channels, [k]: toggle(c.channels[k], id) } })} />
                  ))}
                </div>
              ))}
            </div>
            <SwitchRow label="发送失败时自动重试一次" hint="仅对方明确拒绝或连不上时，15 分钟后只重试失败的渠道；超时等结果不确定的不重试。手动「重新发送」始终可用" checked={c.retry} onChange={(v) => setC({ ...c, retry: v })} />
          </section>
          <section className="space-y-2">
            <h3 className="text-sm font-medium">保留与链接</h3>
            <div className="grid grid-cols-3 gap-3">
              {num(c.retention.daily_days, (n) => setC({ ...c, retention: { ...c.retention, daily_days: n } }), "每日报告（天）")}
              {num(c.retention.weekly_weeks, (n) => setC({ ...c, retention: { ...c.retention, weekly_weeks: n } }), "每周报告（周）")}
              {num(c.retention.alert_days, (n) => setC({ ...c, retention: { ...c.retention, alert_days: n } }), "告警记录（天）")}
            </div>
            <SwitchRow label="通知里附面板链接" hint="仅在启动参数设置了 --site 时；链接不含任何令牌" checked={c.links} onChange={(v) => setC({ ...c, links: v })} />
          </section>
          <Button type="button" variant="ghost" size="sm" onClick={() => setC(defaults)}>恢复默认（全部关闭）</Button>
        </div>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={save} disabled={busy}>{busy ? "保存中…" : "保存"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
