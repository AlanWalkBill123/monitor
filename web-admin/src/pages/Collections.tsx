// Enhanced fork: collecting recovery. The 已收款 dialog, the overview's
// 收款提醒, a node's payment history with correction and undo, and the base
// currency and exchange-rate settings. Every write goes to the hub's admin
// routes in src/recovery.rs and src/finance.rs, which refuse a stale or
// repeated confirmation; nothing here marks anything paid by itself.
import { useRef, useState } from "react"
import { ArrowRight, Banknote, Plus, RefreshCw, Settings2, Undo2, X } from "lucide-react"
import { toast } from "sonner"

import { Field, SwitchRow } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"

import { api, ApiError, type Node } from "@/lib/api"
import { useAssets, useFx } from "@/lib/assetData"
import {
  type Book,
  type Collection,
  collections,
  type FxConfig,
  type FxState,
  type ListedProject,
  type Payment,
  type Rate,
  rateOf,
  type Rates,
  receiptDefaults,
  recoveryCycleLabel,
  requestKey,
  round2,
  today,
} from "@/lib/assets"
import { money, utcOffset } from "@/lib/format"
import { useSettings } from "@/lib/settings"

const fmt = (amount: number, currency: string) => money(round2(amount), currency)

/** 还剩 3 天 / 今天 / 逾期 5 天, with the colour the overview uses for dates. */
export function dueLabel(left: number): { text: string; tone: string } {
  if (left < 0) return { text: `逾期 ${-left} 天`, tone: "text-destructive" }
  if (left === 0) return { text: "今天", tone: "text-over" }
  return { text: `还剩 ${left} 天`, tone: left <= 3 ? "text-near" : "text-muted-foreground" }
}

const when = (ts: number) => (ts ? new Date(ts * 1000).toLocaleString("zh-CN", { hour12: false }) : "从未")

/** Where a rate comes from and how old it is, as one line. */
export function rateText(currency: string, base: string, rate: Rate): string {
  const value = rate.rate >= 1 ? rate.rate.toFixed(4) : rate.rate.toPrecision(4)
  const source = rate.source === "manual" ? "手动" : "自动"
  return `1 ${currency} = ${value} ${base} · ${source}${rate.date ? ` ${rate.date}` : ""}${rate.stale ? " · 已过期" : ""}`
}

// ---- 已收款 ----

type ReceiveFields = ReturnType<typeof receiptDefaults> & { note: string }

/**
 * Confirms one payment. Everything is shown and editable: the amount and
 * currency actually received, the date, the period settled and the next due
 * date. One request key per dialog, so a double click or a retried request is
 * recorded once; a due date moved meanwhile in another tab is refused by the
 * hub.
 */
export function ReceiveDialog({ node, project, onClose, onDone }: {
  node: Pick<Node, "id" | "name">
  project: Pick<ListedProject, "id" | "name" | "counterparty" | "due" | "cycle" | "anchor" | "amount" | "currency">
  onClose: () => void
  onDone: () => void
}) {
  const [f, setF] = useState<ReceiveFields>(() => ({ ...receiptDefaults(project, today()), note: "" }))
  const [key] = useState(requestKey)
  const [busy, setBusy] = useState(false)
  const inFlight = useRef(false)
  const set = <K extends keyof ReceiveFields>(k: K, v: ReceiveFields[K]) => setF({ ...f, [k]: v })
  const ready = f.amount > 0 && /^[A-Za-z]{3}$/.test(f.currency) && !!f.paid_on && !!f.period_from && !!f.period_to && !!f.next_due && f.next_due > (project.due ?? "")

  async function confirm() {
    if (inFlight.current || !ready) return
    inFlight.current = true
    setBusy(true)
    try {
      const r = await api<{ repeat: boolean; payment: Payment }>(`/assets/${node.id}/recovery/${project.id}/payments`, {
        method: "POST",
        body: JSON.stringify({ request: key, expect_due: project.due, ...f, currency: f.currency.toUpperCase() }),
      })
      if (r.repeat) toast.info("这笔收款已经记录过，没有重复记录")
      else toast.success(`${node.name} · ${project.name} 已收款 ${fmt(r.payment.amount, r.payment.currency)}，下次收款日 ${r.payment.due_after}`)
      onDone()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
      // Moved elsewhere: the dialog's due date is no longer the project's.
      if (e instanceof ApiError && e.status === 409) {
        onDone()
        onClose()
      }
    } finally {
      inFlight.current = false
      setBusy(false)
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>确认已收款</DialogTitle>
          <DialogDescription className="leading-relaxed">
            {node.name} · {project.name}{project.counterparty && `（${project.counterparty}）`}：本期 {project.due} 应收 {fmt(project.amount, project.currency)}，{recoveryCycleLabel(project.cycle)}。
            确认后记录这笔收款，并把下次收款日改为下面的日期。
          </DialogDescription>
        </DialogHeader>
        <div className="grid grid-cols-2 gap-3">
          <Field label="实收金额">
            <Input type="number" min="0" step="0.01" value={f.amount || ""} onChange={(e) => set("amount", Number(e.target.value) || 0)} />
          </Field>
          <Field label="实收货币">
            <Input maxLength={3} className="uppercase" spellCheck={false} value={f.currency} onChange={(e) => set("currency", e.target.value.toUpperCase())} />
          </Field>
          <Field label="收款日期">
            <Input type="date" value={f.paid_on} onChange={(e) => set("paid_on", e.target.value)} />
          </Field>
          <Field label="下次收款日">
            <Input type="date" value={f.next_due} onChange={(e) => set("next_due", e.target.value)} />
          </Field>
          <Field label="结算周期开始">
            <Input type="date" value={f.period_from} onChange={(e) => set("period_from", e.target.value)} />
          </Field>
          <Field label="结算周期结束">
            <Input type="date" value={f.period_to} onChange={(e) => set("period_to", e.target.value)} />
          </Field>
          <Field label="备注" className="col-span-2">
            <Input maxLength={200} value={f.note} placeholder="可选，如 转账尾号" onChange={(e) => set("note", e.target.value)} />
          </Field>
        </div>
        {f.next_due && project.due && f.next_due <= project.due && (
          <p className="text-sm text-destructive">下次收款日要晚于本期收款日 {project.due}。</p>
        )}
        <p className="text-xs leading-relaxed text-muted-foreground">
          只记录你确认收到的款项。补交多期时，可以把结算周期和下次收款日往后多填几期，或分几次确认。
        </p>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={confirm} disabled={busy || !ready}>{busy ? "提交中…" : "确认已收款"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

// ---- 收款提醒 ----

/** One reminder row: who, what, when, and the 已收款 button. */
function CollectionRow({ c, onReceive }: { c: Collection; onReceive: (c: Collection) => void }) {
  const due = dueLabel(c.left)
  return (
    <li className="flex flex-wrap items-center gap-x-4 gap-y-1 px-5 py-3 text-sm">
      <div className="min-w-0 flex-1 basis-48">
        <div className="truncate font-medium">{c.node.name} · {c.project.name}</div>
        <div className="truncate text-xs text-muted-foreground">
          {c.project.counterparty || "未填对方昵称"} · {recoveryCycleLabel(c.project.cycle)}
        </div>
      </div>
      <div className="tnum text-right">
        <div className="font-medium">{fmt(c.project.amount, c.project.currency)}</div>
        <div className="text-xs">
          <span className="text-muted-foreground">{c.due} </span>
          <span className={due.tone}>{due.text}</span>
          {c.periods > 1 && <span className="text-destructive"> · 共 {c.periods} 期未收</span>}
        </div>
      </div>
      <Button size="sm" variant={c.left < 0 ? "default" : "outline"} onClick={() => onReceive(c)}>
        <Banknote /> 已收款
      </Button>
    </li>
  )
}

/**
 * The overview's 收款提醒: active projects due within their reminder window,
 * and every overdue one until it is confirmed or its date edited. Shown only
 * on a hub that has recovery projects at all.
 */
export function CollectionReminders({ nodes, go }: { nodes: Node[]; go: (to: string) => void }) {
  const { assets, reload } = useAssets()
  const { fx } = useFx()
  const [receiving, setReceiving] = useState<Collection | null>(null)
  if (!assets || !fx) return null
  const any = Object.values(assets).some((a) => a.projects.length > 0)
  if (!any) return null
  const lead = fx.config.lead
  const list = collections(nodes, assets, today(), lead)
  const overdue = list.filter((c) => c.left < 0).length
  const unset = nodes.reduce((n, node) => n + (assets[node.id]?.projects.filter((p) => p.status === "active" && !p.due).length ?? 0), 0)
  return (
    <Card className="gap-0 p-0">
      <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-b px-5 py-4">
        <h2 className="font-semibold">收款提醒</h2>
        <p className="text-xs text-muted-foreground">
          逾期和 {lead} 天内到期的回血项目（项目可单独设置提前天数）
          {overdue > 0 && <span className="text-destructive"> · {overdue} 项逾期</span>}
        </p>
        <button type="button" onClick={() => go("/admin/assets")} className="ml-auto flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground">
          资产管理 <ArrowRight className="size-3.5" />
        </button>
      </div>
      {list.length === 0 ? (
        <p className="px-5 py-5 text-sm text-muted-foreground">近期没有待收款</p>
      ) : (
        <ul className="divide-y">
          {list.map((c) => <CollectionRow key={`${c.node.id}-${c.project.id}`} c={c} onReceive={setReceiving} />)}
        </ul>
      )}
      {unset > 0 && (
        <p className="border-t px-5 py-2.5 text-xs text-near">
          {unset} 个进行中的回血项目还没有设置下次收款日，不会出现在提醒里。在节点编辑的「资产」里设置。
        </p>
      )}
      {receiving && (
        <ReceiveDialog node={receiving.node} project={receiving.project} onClose={() => setReceiving(null)} onDone={reload} />
      )}
    </Card>
  )
}

// ---- payment history in the node editor ----

function CorrectDialog({ nodeId, payment, onClose, onDone }: { nodeId: number; payment: Payment; onClose: () => void; onDone: () => void }) {
  const [f, setF] = useState({
    amount: payment.amount,
    currency: payment.currency,
    paid_on: payment.paid_on,
    period_from: payment.period_from,
    period_to: payment.period_to,
    note: payment.note,
  })
  const [busy, setBusy] = useState(false)
  const set = <K extends keyof typeof f>(k: K, v: (typeof f)[K]) => setF({ ...f, [k]: v })
  async function save() {
    setBusy(true)
    try {
      await api(`/assets/${nodeId}/payments/${payment.id}`, { method: "PUT", body: JSON.stringify(f) })
      toast.success("收款记录已修改")
      onDone()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>修改收款记录</DialogTitle>
          <DialogDescription>修改金额、日期或结算周期。下次收款日不会改变；要退回收款日，请撤销这条记录。</DialogDescription>
        </DialogHeader>
        <div className="grid grid-cols-2 gap-3">
          <Field label="实收金额"><Input type="number" min="0" step="0.01" value={f.amount || ""} onChange={(e) => set("amount", Number(e.target.value) || 0)} /></Field>
          <Field label="实收货币"><Input maxLength={3} className="uppercase" value={f.currency} onChange={(e) => set("currency", e.target.value.toUpperCase())} /></Field>
          <Field label="收款日期"><Input type="date" value={f.paid_on} onChange={(e) => set("paid_on", e.target.value)} /></Field>
          <div />
          <Field label="结算周期开始"><Input type="date" value={f.period_from} onChange={(e) => set("period_from", e.target.value)} /></Field>
          <Field label="结算周期结束"><Input type="date" value={f.period_to} onChange={(e) => set("period_to", e.target.value)} /></Field>
          <Field label="备注" className="col-span-2"><Input maxLength={200} value={f.note} onChange={(e) => set("note", e.target.value)} /></Field>
        </div>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={save} disabled={busy}>{busy ? "保存中…" : "保存"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/**
 * Undo: the hub puts the due date back only when nothing moved it since.
 * Otherwise it says so, and the record can be deleted alone, the due date
 * left as it is now.
 */
function UndoDialog({ nodeId, payment, onClose, onDone }: { nodeId: number; payment: Payment; onClose: () => void; onDone: () => void }) {
  const [busy, setBusy] = useState(false)
  const [blocked, setBlocked] = useState("")
  async function run(keepDue: boolean) {
    setBusy(true)
    try {
      await api(`/assets/${nodeId}/payments/${payment.id}${keepDue ? "?keep_due=true" : ""}`, { method: "DELETE" })
      toast.success(keepDue ? "收款记录已删除，收款日未改变" : `已撤销，下次收款日恢复为 ${payment.due_before}`)
      onDone()
      onClose()
    } catch (e) {
      if (e instanceof ApiError && e.status === 409) setBlocked(e.message)
      else toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>撤销这笔收款？</DialogTitle>
          <DialogDescription className="leading-relaxed">
            {payment.project_name} · {payment.paid_on} 收到 {fmt(payment.amount, payment.currency)}。
            撤销会删除这条记录，并把下次收款日从 {payment.due_after} 恢复为 {payment.due_before}。
          </DialogDescription>
        </DialogHeader>
        {blocked && <p className="text-sm text-destructive">{blocked}</p>}
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          {blocked
            ? <Button variant="destructive" onClick={() => run(true)} disabled={busy}>只删除记录</Button>
            : <Button variant="destructive" onClick={() => run(false)} disabled={busy}>{busy ? "处理中…" : "撤销"}</Button>}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/** A node's payments, newest first, each correctable and undoable. */
export function PaymentHistory({ nodeId, book, locked, onChanged }: {
  nodeId: number
  book: Book
  /** Unsaved project edits: a payment change would make them stale, so it waits. */
  locked: boolean
  onChanged: () => void
}) {
  const [correcting, setCorrecting] = useState<Payment | null>(null)
  const [undoing, setUndoing] = useState<Payment | null>(null)
  const [all, setAll] = useState(false)
  const payments = [...book.payments].reverse()
  if (payments.length === 0) return <p className="text-xs text-muted-foreground">还没有收款记录。</p>
  const shown = all ? payments : payments.slice(0, 5)
  return (
    <div className="space-y-1.5">
      {locked && <p className="text-xs text-near">回血项目有未保存的修改，保存后才能修改或撤销收款记录。</p>}
      <ul className="divide-y rounded-md border text-sm">
        {shown.map((p) => (
          <li key={p.id} className="flex flex-wrap items-center gap-x-3 gap-y-0.5 px-3 py-2">
            <span className="tnum w-24 shrink-0 text-muted-foreground">{p.paid_on}</span>
            <span className="min-w-0 flex-1 basis-32 truncate">
              {p.project_name}
              {!book.projects.some((x) => x.id === p.project) && <span className="text-xs text-muted-foreground">（项目已删除）</span>}
              <span className="block text-xs text-muted-foreground">结算 {p.period_from} – {p.period_to}{p.note && ` · ${p.note}`}</span>
            </span>
            <span className="tnum font-medium">{fmt(p.amount, p.currency)}</span>
            <span className="flex">
              <Button type="button" size="sm" variant="ghost" disabled={locked} onClick={() => setCorrecting(p)}>修改</Button>
              <Button type="button" size="sm" variant="ghost" disabled={locked} onClick={() => setUndoing(p)}><Undo2 /> 撤销</Button>
            </span>
          </li>
        ))}
      </ul>
      {payments.length > 5 && (
        <Button type="button" variant="ghost" size="sm" className="text-muted-foreground" onClick={() => setAll(!all)}>
          {all ? "收起" : `显示全部 ${payments.length} 条`}
        </Button>
      )}
      {correcting && <CorrectDialog nodeId={nodeId} payment={correcting} onClose={() => setCorrecting(null)} onDone={onChanged} />}
      {undoing && <UndoDialog nodeId={nodeId} payment={undoing} onClose={() => setUndoing(null)} onDone={onChanged} />}
    </div>
  )
}

// ---- base currency and exchange rates ----

/** What the asset page says about the rates it converted with. */
export function RateStatus({ fx, rates, used, missing }: {
  fx: FxState | null
  rates: Rates
  used: { currency: string; rate: Rate }[]
  missing: { currency: string; nodes: number }[]
}) {
  const stale = used.filter((u) => u.rate.stale)
  return (
    <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
      <span>基准货币 <span className="font-medium text-foreground">{rates.base}</span></span>
      {used.length > 0 && (
        <span className="tnum">
          {used.slice(0, 4).map((u) => rateText(u.currency, rates.base, u.rate)).join("；")}
          {used.length > 4 && ` 等 ${used.length} 种`}
        </span>
      )}
      {fx && fx.rates.fetched_at > 0 && <span>{fx.rates.provider} 汇率更新于 {when(fx.rates.fetched_at)}</span>}
      {stale.length > 0 && <Badge variant="outline" className="text-near">{stale.map((s) => s.currency).join("、")} 汇率已过期</Badge>}
      {missing.length > 0 && (
        <Badge variant="outline" className="text-near">
          缺少汇率：{missing.map((m) => `${m.currency}（${m.nodes} 台）`).join("、")}，未计入合计
        </Badge>
      )}
    </div>
  )
}

/**
 * The base currency, automatic rates, manual rates and the reminder settings.
 * Fetching sends no data of this hub's: the hub asks one fixed address for
 * the whole table.
 */
export function FxDialog({ fx, currencies, onClose, onSaved }: {
  fx: FxState
  /** Currencies in use on this hub, offered for manual rates. */
  currencies: string[]
  onClose: () => void
  onSaved: () => void
}) {
  const [c, setC] = useState<FxConfig>(fx.config)
  const settings = useSettings(true).s
  const zone = settings ? `${settings.timezone ? String(settings.timezone) : "hub 所在机器的系统时区"}，当前 ${utcOffset(Number(settings.timezone_offset ?? 0))}` : "hub 时区"
  const [busy, setBusy] = useState(false)
  const [fetching, setFetching] = useState(false)
  const set = <K extends keyof FxConfig>(k: K, v: FxConfig[K]) => setC({ ...c, [k]: v })
  const rates: Rates = { base: c.base, manual: c.manual, quotes: fx.rates.quotes, provider: fx.rates.provider, today: today() }
  const needed = [...new Set(currencies)].filter((x) => x !== c.base).sort()

  async function save() {
    setBusy(true)
    try {
      const body = { ...c, base: c.base.toUpperCase(), manual: c.manual.filter((m) => m.from && m.rate > 0) }
      await api("/assets/config", { method: "PUT", body: JSON.stringify(body) })
      toast.success("已保存")
      onSaved()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setBusy(false)
    }
  }
  async function refresh() {
    setFetching(true)
    try {
      const r = await api<{ count: number }>("/assets/rates/refresh", { method: "POST" })
      toast.success(`已从 ${fx.rates.provider} 更新 ${r.count} 种货币的汇率`)
      onSaved()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      setFetching(false)
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="max-h-[90vh] overflow-y-auto sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>币种与汇率</DialogTitle>
          <DialogDescription>合计换算成基准货币显示，原币种金额保留在明细里。没有汇率的币种不会按 1:1 换算，而是单独列出。</DialogDescription>
        </DialogHeader>
        <div className="space-y-5">
          <Field label="基准货币" hint="三个字母的代码，如 CNY、USD、HKD">
            <Input maxLength={3} className="w-28 uppercase" value={c.base} onChange={(e) => set("base", e.target.value.toUpperCase())} />
          </Field>

          <section className="space-y-2 rounded-lg border bg-muted/30 p-3">
            <SwitchRow
              label="自动更新汇率"
              hint={`由 hub 每天最多从 ${fx.rates.provider}（frankfurter.dev，各国央行参考汇率）获取一次。请求固定地址、不带任何参数，不发送节点、金额或币种等信息。`}
              checked={c.auto}
              onChange={(v) => set("auto", v)}
            />
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
              <span>上次获取 {when(fx.rates.fetched_at)}</span>
              {fx.attempt.error && <span className="text-near">上次尝试失败（{when(fx.attempt.at)}）：{fx.attempt.error}，继续使用之前的汇率</span>}
              <Button type="button" size="sm" variant="outline" className="ml-auto" onClick={refresh} disabled={fetching}>
                <RefreshCw /> {fetching ? "获取中…" : "立即获取"}
              </Button>
            </div>
          </section>

          <section className="space-y-2">
            <h3 className="text-sm font-medium">在用币种的汇率</h3>
            {needed.length === 0 ? (
              <p className="text-xs text-muted-foreground">所有金额都是 {c.base}，不需要汇率。</p>
            ) : (
              <ul className="tnum space-y-1 text-xs">
                {needed.map((cur) => {
                  const r = rateOf(rates, cur)
                  return (
                    <li key={cur} className={r ? (r.stale ? "text-near" : "text-muted-foreground") : "text-destructive"}>
                      {r ? rateText(cur, c.base, r) : `${cur}：没有汇率，未计入合计。打开自动更新或在下面手动填写`}
                    </li>
                  )
                })}
              </ul>
            )}
          </section>

          <section className="space-y-2">
            <h3 className="text-sm font-medium">手动汇率</h3>
            <p className="text-xs text-muted-foreground">优先于自动汇率。日期记录为填写当天。</p>
            {c.manual.map((m, i) => (
              <div key={i} className="flex flex-wrap items-center gap-2 text-sm">
                <span>1</span>
                <Input aria-label="货币" maxLength={3} className="w-20 uppercase" value={m.from} onChange={(e) => set("manual", c.manual.map((x, j) => (j === i ? { ...x, from: e.target.value.toUpperCase(), date: today() } : x)))} />
                <span>=</span>
                <Input aria-label="汇率" type="number" min="0" step="any" className="w-32" value={m.rate || ""} onChange={(e) => set("manual", c.manual.map((x, j) => (j === i ? { ...x, rate: Number(e.target.value) || 0, date: today() } : x)))} />
                <Input aria-label="目标货币" maxLength={3} className="w-20 uppercase" value={m.to} onChange={(e) => set("manual", c.manual.map((x, j) => (j === i ? { ...x, to: e.target.value.toUpperCase(), date: today() } : x)))} />
                <span className="text-xs text-muted-foreground">{m.date}</span>
                <Button type="button" variant="ghost" size="icon" aria-label="移除" onClick={() => set("manual", c.manual.filter((_, j) => j !== i))}><X /></Button>
              </div>
            ))}
            <Button
              type="button"
              variant="outline"
              size="sm"
              onClick={() => set("manual", [...c.manual, { from: needed.find((x) => !rateOf(rates, x)) ?? "", to: c.base, rate: 0, date: today() }])}
            >
              <Plus /> 添加手动汇率
            </Button>
          </section>

          <section className="space-y-3 border-t pt-4">
            <h3 className="text-sm font-medium">收款提醒</h3>
            <Field label="默认提前天数" hint="回血项目没有单独设置时使用；逾期的项目会一直提醒到确认收款">
              <Input type="number" min="0" max="90" className="w-28" value={c.lead} onChange={(e) => set("lead", Math.max(0, Math.min(90, Math.round(Number(e.target.value) || 0))))} />
            </Field>
            <SwitchRow
              label="每日收款汇总通知"
              hint={`按 hub 时区（「设置 → 时区」：${zone}）每天 9 点后通过「通知」里已配置的渠道发给管理员一次，列出逾期和即将到期的收款，逾期天数也按这个时区算；不会发给对方`}
              checked={c.notify}
              onChange={(v) => set("notify", v)}
            />
          </section>
        </div>
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={save} disabled={busy || !/^[A-Za-z]{3}$/.test(c.base)}>{busy ? "保存中…" : "保存"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/**
 * The asset page's settings button: base currency and rates, with an amber dot
 * while a rate is missing or stale, so the warning and the place to fix it
 * sit together.
 */
export function FxButton({ base, attention, onClick }: { base: string; attention: boolean; onClick: () => void }) {
  return (
    <Button type="button" variant="outline" size="sm" onClick={onClick} className="relative" aria-label={`币种与汇率设置，基准货币 ${base}${attention ? "，有汇率缺失或已过期" : ""}`}>
      <Settings2 /> 币种与汇率 <span className="tnum text-muted-foreground">· {base}</span>
      {attention && <span className="absolute -top-1 -right-1 size-2.5 rounded-full bg-near ring-2 ring-background" aria-hidden />}
    </Button>
  )
}
