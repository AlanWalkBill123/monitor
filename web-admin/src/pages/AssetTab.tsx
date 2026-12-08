// Enhanced fork: the node editor's 资产 page. Its draft is held here and saved
// by the editor's one 保存 button, after the node itself, through
// PUT /api/assets/{id}. Cost is never entered here: it is the 计费 page's price
// and cycle, read live from the editor so the figures follow what is typed.
import { useCallback, useEffect, useMemo, useRef, useState } from "react"
import { Banknote, ChevronDown, ChevronRight, Plus, Trash2, X } from "lucide-react"

import { Field, OptionRow, Segments, TEXT_BOX } from "@/components/common"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"

import { api } from "@/lib/api"
import { loadAsset, loadAssets, loadBook, useFx } from "@/lib/assetData"
import {
  type Asset,
  type Book,
  economics,
  INTENTS,
  type Intent,
  overduePeriods,
  type Project,
  PROJECT_STATUS,
  type ProjectStatus,
  PURPOSES,
  type Rates,
  RECOVERY_CYCLES,
  recoveryCycleLabel,
  round2,
  STATUS_LABEL,
  today,
  UNUSED,
} from "@/lib/assets"
import { money } from "@/lib/format"
import { useSettings } from "@/lib/settings"
import { dueLabel, PaymentHistory, ReceiveDialog } from "@/pages/Collections"
import { EMPTY_META, metaByName, type ServiceMeta } from "@/lib/services"
import { ServiceList } from "@/pages/ServiceMeta"

/** The metadata map in one order, whichever side sorted it. */
const canonMeta = (r: Record<string, ServiceMeta>) =>
  JSON.stringify(Object.keys(r).sort().map((k) => [k, { ...EMPTY_META, ...r[k] }]))

const daysUntil = (date: string) => Math.round((Date.parse(date) - Date.parse(today())) / 86_400_000)

/**
 * The record being edited, the node's recovery projects, the tags in use on
 * other nodes for suggestions, and a save that sends each part only when it
 * changed: the main record to PUT /api/assets/{id}, the projects to
 * PUT /api/assets/{id}/recovery with the version they were read at. Loaded
 * when the editor opens, not when the page is first shown, so a failure to
 * load is visible on the page that needs it and never blocks saving the node.
 */
export function useAssetDraft(id: number) {
  const [draft, setDraft] = useState<Asset | null>(null)
  const [book, setBook] = useState<Book | null>(null)
  const [projects, setProjects] = useState<Project[]>([])
  const [error, setError] = useState("")
  const [used, setUsed] = useState<string[]>([])
  // Each part as last loaded or saved, to tell an edit from none.
  const [loaded, setLoaded] = useState("")
  const [loadedProjects, setLoadedProjects] = useState("[]")
  // Enhanced fork (Phase 11): each service's structured details, by row.
  const [meta, setMeta] = useState<ServiceMeta[]>([])
  const [loadedMeta, setLoadedMeta] = useState("[]")
  const [facts, setFacts] = useState<{ os: string; kernel: string; agent_version: string } | null>(null)
  const { rates } = useFx()
  useEffect(() => {
    Promise.all([loadAsset(id), loadBook(id), loadAssets()]).then(
      ([mine, b, all]) => {
        setLoaded(JSON.stringify(mine))
        setDraft(mine)
        setBook(b)
        setProjects(b.projects)
        setLoadedProjects(JSON.stringify(b.projects))
        setUsed([...new Set(Object.values(all).flatMap((a) => a.purposes))])
        api<{ meta: Record<string, ServiceMeta>; node: { os: string; kernel: string; agent_version: string } }>(`/assets/${id}/services`).then(
          (r) => {
            setMeta(mine.services.map((sv) => ({ ...EMPTY_META, ...r.meta[sv.name] })))
            setLoadedMeta(canonMeta(r.meta))
            setFacts(r.node)
          },
          // An older hub has no such route: the list works as before.
          () => setMeta(mine.services.map(() => EMPTY_META)),
        )
      },
      (e: Error) => setError(e.message),
    )
  }, [id])
  /** After a payment changed the book elsewhere: its projects as they now stand. */
  const reloadBook = useCallback(() => {
    loadBook(id).then(
      (b) => {
        setBook(b)
        setProjects(b.projects)
        setLoadedProjects(JSON.stringify(b.projects))
      },
      (e: Error) => setError(e.message),
    )
  }, [id])
  const mainDirty = !!draft && JSON.stringify(draft) !== loaded
  const projectsDirty = !!book && JSON.stringify(projects) !== loadedProjects
  const metaDirty = !!draft && canonMeta(metaByName(draft.services, meta)) !== loadedMeta
  return {
    id,
    draft,
    setDraft,
    book,
    projects,
    setProjects,
    projectsDirty,
    reloadBook,
    rates,
    error,
    used,
    meta,
    facts,
    /** The service rows and their details, changed together so they stay aligned. */
    setServices(services: Asset["services"], list: ServiceMeta[]) {
      if (draft) setDraft({ ...draft, services })
      setMeta(list)
    },
    dirty: mainDirty || projectsDirty || metaDirty,
    async save() {
      if (draft && mainDirty) {
        // What was left blank is dropped rather than refused: an empty service row.
        const body: Asset = { ...draft, services: draft.services.filter((s) => s.name.trim() || s.note.trim()) }
        await api(`/assets/${id}`, { method: "PUT", body: JSON.stringify(body) })
        setLoaded(JSON.stringify(draft))
      }
      if (draft && (metaDirty || mainDirty)) {
        const r = await api<{ meta: Record<string, ServiceMeta> }>(`/assets/${id}/services`, {
          method: "PUT",
          body: JSON.stringify({ meta: metaByName(draft.services, meta) }),
        })
        setLoadedMeta(canonMeta(r.meta))
      }
      if (book && projectsDirty) {
        const r = await api<{ book: Book }>(`/assets/${id}/recovery`, {
          method: "PUT",
          body: JSON.stringify({ version: book.version, projects }),
        })
        setBook(r.book)
        setProjects(r.book.projects)
        setLoadedProjects(JSON.stringify(r.book.projects))
      }
    },
  }
}

export type AssetDraft = ReturnType<typeof useAssetDraft>

const fmt = (amount: number | null, currency: string) => (amount === null ? "—" : money(round2(amount), currency))

export function AssetFields({ asset, price, currency, cycle }: {
  asset: AssetDraft
  /** The 计费 page's values as typed. */
  price: number
  currency: string
  cycle: string
}) {
  const draft = asset.draft!
  const { setDraft, used, rates } = asset
  // Unknown until the settings load, so no warning flashes for a hub that has it off.
  const settings = useSettings(true).s
  const autoRenew = settings ? settings.auto_renew !== "off" : false
  const set = <K extends keyof Asset>(k: K, v: Asset[K]) => setDraft({ ...draft, [k]: v })
  const [tag, setTag] = useState("")
  const suggestions = useMemo(() => [...new Set([...PURPOSES, ...used])], [used])
  const unused = draft.purposes.includes(UNUSED)

  // 暂无用途 stands alone, as the hub requires: picking it clears the rest,
  // and picking another purpose clears it.
  const toggle = (p: string) => {
    if (draft.purposes.includes(p)) return set("purposes", draft.purposes.filter((x) => x !== p))
    if (p === UNUSED) return set("purposes", [UNUSED])
    if (draft.purposes.length >= 8) return
    set("purposes", [...draft.purposes.filter((x) => x !== UNUSED), p])
  }
  const addTag = () => {
    const t = tag.trim().slice(0, 16)
    if (t && !draft.purposes.includes(t)) toggle(t)
    setTag("")
  }

  const e = economics({ price, currency: currency.toUpperCase(), billing_cycle: cycle }, { ...draft, projects: asset.projects }, rates)
  return (
    <div className="space-y-5">
      <section className="space-y-2">
        <h3 className="text-sm font-medium">用途</h3>
        <div className="flex flex-wrap gap-1.5">
          {[...suggestions, ...draft.purposes.filter((p) => !suggestions.includes(p))].map((p) => {
            const on = draft.purposes.includes(p)
            return (
              <button
                key={p}
                type="button"
                aria-pressed={on}
                onClick={() => toggle(p)}
                className={`rounded-full border px-2.5 py-0.5 text-xs transition-colors ${on ? "border-foreground bg-foreground text-background" : "text-foreground/70 hover:border-foreground/40 hover:text-foreground"}`}
              >
                {p}
              </button>
            )
          })}
        </div>
        <div className="flex gap-2">
          <Input
            value={tag}
            maxLength={16}
            onChange={(ev) => setTag(ev.target.value)}
            onKeyDown={(ev) => { if (ev.key === "Enter") { ev.preventDefault(); addTag() } }}
            placeholder="自定义用途，回车添加"
            className="max-w-56"
          />
          <Button type="button" variant="outline" size="sm" onClick={addTag} disabled={!tag.trim()}>
            <Plus /> 添加
          </Button>
        </div>
        <p className="text-xs text-muted-foreground">
          可多选。不选为「未分类」；「{UNUSED}」需手动选择，且不能与其他用途同时存在。
        </p>
      </section>

      <div className="grid gap-3 sm:grid-cols-2">
        <OptionRow title="重要节点" hint="利用率再低也有价值，如密码库、反代、备份、备用线路" toggle>
          <Switch checked={draft.important} onCheckedChange={(v) => set("important", v)} />
        </OptionRow>
        <Field label="商家" hint="仅管理员可见">
          <Input value={draft.provider} maxLength={40} onChange={(ev) => set("provider", ev.target.value)} placeholder="如 Example Cloud" />
        </Field>
      </div>

      <section className="space-y-2">
        <h3 className="text-sm font-medium">续费意向</h3>
        <Segments<Intent> label="续费意向" options={INTENTS} value={draft.intent} onPick={(v) => set("intent", v)} />
        <p className="text-xs text-muted-foreground">仅作记录和提醒，不会自动续费、取消或删除任何东西。</p>
        {draft.intent === "drop" && autoRenew && (
          <p className="text-xs text-amber-600 dark:text-amber-400">
            「设置」里的自动顺延已开启：到期后若节点仍在线，hub 会自动顺延到期日，与「到期不续」不一致。需要时请关闭自动顺延。
          </p>
        )}
      </section>

      <section className="space-y-3 rounded-lg border bg-muted/30 p-3">
        <div>
          <h3 className="text-sm font-medium">回血项目</h3>
          <p className="text-xs text-muted-foreground">出租、共享转发等周期性收入，每项单独设置金额、周期和收款日。预期金额不是到账记录；收到款后点「已收款」记录。</p>
        </div>
        <Projects asset={asset} currency={currency.toUpperCase() || rates.base} />
        <Economy e={e} rates={rates} price={price} free={draft.free} onFree={(v) => set("free", v)} />
      </section>

      {asset.book && asset.book.payments.length > 0 && (
        <section className="space-y-2">
          <h3 className="text-sm font-medium">收款记录</h3>
          <PaymentHistory nodeId={asset.id} book={asset.book} locked={asset.projectsDirty} onChanged={asset.reloadBook} />
        </section>
      )}

      <ServiceList asset={asset} />

      <Field label="私有备注" hint="仅管理员可见，最多 1000 字">
        <textarea
          className={`${TEXT_BOX} min-h-20 text-sm`}
          maxLength={1000}
          value={draft.notes}
          onChange={(ev) => set("notes", ev.target.value)}
        />
      </Field>
      {unused && draft.important && (
        <p className="text-xs text-amber-600 dark:text-amber-400">同时标记了「重要节点」和「{UNUSED}」，请确认。</p>
      )}
    </div>
  )
}

/** The live figures: what the node costs and brings back per month, and the difference, in the base currency. */
function Economy({ e, rates, price, free, onFree }: {
  e: ReturnType<typeof economics>
  rates: Rates
  price: number
  free: boolean
  onFree: (v: boolean) => void
}) {
  const cost = e.cost
  const base = rates.base
  const original = cost.monthly !== null && cost.currency !== base ? fmt(cost.monthly, cost.currency) : null
  return (
    <div className="space-y-2 border-t pt-3 text-sm">
      {!(price > 0) && (
        <label className="flex cursor-pointer items-center justify-between gap-4">
          <span>
            <span className="block">确认为免费机器</span>
            <span className="block text-xs text-muted-foreground">「计费」里价格为空时，未确认的按「未填成本」处理，不计入合计</span>
          </span>
          <Switch checked={free} onCheckedChange={onFree} />
        </label>
      )}
      <div className="tnum grid grid-cols-2 gap-x-4 gap-y-1 sm:grid-cols-4">
        <Figure label="月均成本">
          {cost.state === "unknown" ? <span className="text-near">未填成本</span>
            : cost.state === "once" ? "一次性"
            : cost.state === "unsupported" ? "周期无法识别"
            : cost.state === "free" ? <>{fmt(0, base)} <span className="text-xs font-normal text-muted-foreground">免费</span></>
            : e.costBase === null ? <>{fmt(cost.monthly, cost.currency)} <span className="text-xs font-normal text-near">缺汇率</span></>
            : fmt(e.costBase, base)}
          {original && e.costBase !== null && <span className="block text-xs font-normal text-muted-foreground">{original}</span>}
        </Figure>
        <Figure label="月均预期回血">
          {e.lines.length === 0 ? "—" : e.recoveryBase === null ? <span className="text-near">缺汇率</span> : fmt(e.recoveryBase, base)}
          {e.lines.length > 0 && e.lines.some((l) => l.currency !== base) && (
            <span className="block text-xs font-normal text-muted-foreground">{e.lines.map((l) => fmt(l.monthly, l.currency)).join(" + ")}</span>
          )}
        </Figure>
        <Figure label="每月净支出">
          {e.net === null ? "—" : e.net < 0
            ? <span className="text-emerald-600 dark:text-emerald-400">净回血 {fmt(-e.net, base)}</span>
            : fmt(e.net, base)}
        </Figure>
        <Figure label="回血覆盖率">{e.ratio === null ? "—" : `${Math.round(e.ratio * 100)}%`}</Figure>
      </div>
      {e.missing.length > 0 && (
        <p className="text-xs text-near">缺少 {e.missing.join("、")} 到 {base} 的汇率，相关金额无法换算。可在「资产管理 → 币种与汇率」里设置。</p>
      )}
      {e.status === "nocost" && <p className="text-xs text-muted-foreground">成本未知、一次性或周期无法识别，无法计算净支出。</p>}
      {(e.status === "full" || e.status === "partial") && (
        <p className="text-xs text-muted-foreground">{STATUS_LABEL[e.status]}。按月折算并换算成 {base}，年付等不代表每月实际付款；只计进行中的项目。</p>
      )}
    </div>
  )
}

function Figure({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div>
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="font-medium">{children}</div>
    </div>
  )
}

// ---- recovery projects ----

const CUSTOM = "__custom__"

function newProject(currency: string): Project {
  return { id: "", name: "", counterparty: "", amount: 0, currency, cycle: "monthly", due: null, anchor: null, lead: null, status: "active", notes: "" }
}

/** One compact line per project, opened to edit; a new one opens straight away. */
function Projects({ asset, currency }: { asset: AssetDraft; currency: string }) {
  const { projects, setProjects, book } = asset
  const [open, setOpen] = useState<number | null>(null)
  const [receiving, setReceiving] = useState<Project | null>(null)
  const update = (i: number, patch: Partial<Project>) => setProjects(projects.map((p, j) => (j === i ? { ...p, ...patch } : p)))
  const paidFor = (id: string) => book?.payments.filter((p) => p.project === id).length ?? 0
  return (
    <div className="space-y-2">
      {projects.length === 0 && <p className="text-xs text-muted-foreground">还没有回血项目。</p>}
      {projects.length > 0 && (
        <ul className="divide-y rounded-md border bg-background">
          {projects.map((p, i) => {
            const expanded = open === i
            const saved = !!p.id && !!book?.projects.some((x) => x.id === p.id && x.due === p.due && x.status === p.status)
            const left = p.due ? daysUntil(p.due) : null
            const due = left === null ? null : dueLabel(left)
            const behind = p.status === "active" ? overduePeriods(p, today()) : 0
            return (
              <li key={p.id || `new-${i}`}>
                <div className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2 text-sm">
                  <button type="button" onClick={() => setOpen(expanded ? null : i)} className="flex min-w-0 flex-1 basis-40 items-center gap-1.5 text-left" aria-expanded={expanded}>
                    {expanded ? <ChevronDown className="size-4 shrink-0" /> : <ChevronRight className="size-4 shrink-0" />}
                    <span className="min-w-0 truncate">
                      <span className="font-medium">{p.name || "未命名项目"}</span>
                      {p.counterparty && <span className="text-muted-foreground"> · {p.counterparty}</span>}
                    </span>
                  </button>
                  <span className="tnum text-muted-foreground">{p.amount > 0 ? money(p.amount, p.currency) : "—"} · {recoveryCycleLabel(p.cycle)}</span>
                  {p.status !== "active" ? (
                    <Badge variant="outline">{PROJECT_STATUS.find((s) => s.key === p.status)!.label}</Badge>
                  ) : !p.due ? (
                    <Badge variant="outline" className="text-near">需配置收款日</Badge>
                  ) : (
                    <span className="tnum text-xs">
                      <span className="text-muted-foreground">{p.due} </span><span className={due!.tone}>{due!.text}</span>
                      {behind > 1 && <span className="text-destructive"> · {behind} 期未收</span>}
                    </span>
                  )}
                  {p.status !== "ended" && p.due && (
                    <Button
                      type="button"
                      size="sm"
                      variant="outline"
                      disabled={!saved || asset.projectsDirty}
                      title={!saved || asset.projectsDirty ? "先保存对回血项目的修改" : undefined}
                      onClick={() => setReceiving(p)}
                    >
                      <Banknote /> 已收款
                    </Button>
                  )}
                </div>
                {expanded && (
                  <ProjectFields
                    p={p}
                    payments={paidFor(p.id)}
                    onChange={(patch) => update(i, patch)}
                    onRemove={() => { setProjects(projects.filter((_, j) => j !== i)); setOpen(null) }}
                  />
                )}
              </li>
            )
          })}
        </ul>
      )}
      {projects.length < 20 && (
        <Button type="button" variant="outline" size="sm" onClick={() => { setProjects([...projects, newProject(currency)]); setOpen(projects.length) }}>
          <Plus /> 添加回血项目
        </Button>
      )}
      {receiving && (
        <ReceiveDialog
          node={{ id: asset.id, name: "本节点" }}
          project={receiving}
          onClose={() => setReceiving(null)}
          onDone={asset.reloadBook}
        />
      )}
    </div>
  )
}

function ProjectFields({ p, payments, onChange, onRemove }: {
  p: Project
  payments: number
  onChange: (patch: Partial<Project>) => void
  onRemove: () => void
}) {
  const named = RECOVERY_CYCLES.some((c) => c.key === p.cycle)
  const months = /^(\d+)m$/.exec(p.cycle)?.[1] ?? ""
  const [confirmRemove, setConfirmRemove] = useState(false)
  return (
    <div className="space-y-3 border-t bg-muted/20 px-3 py-3">
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
        <Field label="项目名称" className="col-span-2">
          <Input value={p.name} maxLength={40} placeholder="如 出租 1 核 1G" onChange={(ev) => onChange({ name: ev.target.value })} />
        </Field>
        <Field label="对方昵称" className="col-span-2">
          <Input value={p.counterparty} maxLength={40} placeholder="可选，仅自己可见" onChange={(ev) => onChange({ counterparty: ev.target.value })} />
        </Field>
        <Field label="金额">
          <Input type="number" min="0" step="0.01" value={p.amount || ""} onChange={(ev) => onChange({ amount: Number(ev.target.value) || 0 })} />
        </Field>
        <Field label="货币">
          <Input maxLength={3} className="uppercase" spellCheck={false} value={p.currency} onChange={(ev) => onChange({ currency: ev.target.value.toUpperCase() })} />
        </Field>
        <Field label="收款周期">
          <Select value={named ? p.cycle : CUSTOM} onValueChange={(v) => onChange({ cycle: v === CUSTOM ? `${months || 2}m` : v })}>
            <SelectTrigger className="w-full"><SelectValue /></SelectTrigger>
            <SelectContent position="popper">
              {RECOVERY_CYCLES.map((c) => <SelectItem key={c.key} value={c.key}>{c.label}</SelectItem>)}
              <SelectItem value={CUSTOM}>自定义月数</SelectItem>
            </SelectContent>
          </Select>
        </Field>
        {named ? <div className="hidden sm:block" /> : (
          <Field label="每几个月">
            <Input type="number" min="1" max="120" value={months} onChange={(ev) => onChange({ cycle: `${Math.max(1, Math.min(120, Math.round(Number(ev.target.value) || 1)))}m` })} />
          </Field>
        )}
        <Field label="下次收款日" className="col-span-2 sm:col-span-1">
          <Input type="date" value={p.due ?? ""} onChange={(ev) => onChange({ due: ev.target.value || null })} />
        </Field>
        <Field label="提前提醒（天）" className="col-span-2 sm:col-span-1">
          <Input type="number" min="0" max="90" placeholder="默认" value={p.lead ?? ""} onChange={(ev) => onChange({ lead: ev.target.value === "" ? null : Math.max(0, Math.min(90, Math.round(Number(ev.target.value)))) })} />
        </Field>
        <Field label="状态" className="col-span-2">
          <Segments<ProjectStatus> label="项目状态" options={PROJECT_STATUS} value={p.status} onPick={(v) => onChange({ status: v })} />
        </Field>
      </div>
      {!p.due && p.status === "active" && (
        <p className="text-xs text-near">还没有下次收款日：不会出现在收款提醒和日历里。填写后按周期自动推算后续日期，不会自动标记已收款。</p>
      )}
      <Field label="项目备注" hint="仅管理员可见，最多 500 字">
        <textarea className={`${TEXT_BOX} min-h-16 text-sm`} maxLength={500} value={p.notes} onChange={(ev) => onChange({ notes: ev.target.value })} />
      </Field>
      <div className="flex flex-wrap items-center gap-2">
        {confirmRemove ? (
          <>
            <span className="text-xs text-destructive">
              {payments > 0 ? `删除项目会保留它的 ${payments} 条收款记录。不再收款时更适合改为「已结束」。` : "确定删除这个项目？"}
            </span>
            <Button type="button" size="sm" variant="destructive" onClick={onRemove}><Trash2 /> 删除</Button>
            <Button type="button" size="sm" variant="ghost" onClick={() => setConfirmRemove(false)}><X /> 取消</Button>
          </>
        ) : (
          <Button type="button" size="sm" variant="ghost" className="text-muted-foreground" onClick={() => setConfirmRemove(true)}><Trash2 /> 删除项目</Button>
        )}
      </div>
    </div>
  )
}

/**
 * Enhanced fork: on the 计费 page, beside the price. A price of 0 is stored
 * the same whether typed or never entered, so whether it means free is kept in
 * the asset record's `free` flag. Typing 0 in this editor confirms it; a price
 * above 0 typed here clears it. Opening a node never changes it: a legacy 0
 * stays unconfirmed until someone ticks the box.
 */
export function FreeToggle({ asset, price }: { asset: AssetDraft; price: string }) {
  const draft = asset.draft
  const [initial] = useState(price)
  const [initialFree] = useState(asset.draft?.free ?? false)
  // What this control last set by itself, so that clearing a typed 0 undoes
  // it without undoing a box ticked by hand.
  const auto = useRef<boolean | null>(null)
  const typedZero = /^\s*0+(\.0*)?\s*$/.test(price)
  const positive = Number(price) > 0
  const { setDraft } = asset
  useEffect(() => {
    if (!draft) return
    if (price === initial) {
      if (auto.current !== null && draft.free === auto.current && draft.free !== initialFree) setDraft({ ...draft, free: initialFree })
      auto.current = null
      return
    }
    if (typedZero && !draft.free) { auto.current = true; setDraft({ ...draft, free: true }) }
    if (positive && draft.free) { auto.current = false; setDraft({ ...draft, free: false }) }
  }, [price, initial, initialFree, typedZero, positive, draft, setDraft])
  if (!draft || positive) return null
  return (
    <label className="col-span-2 flex cursor-pointer items-start gap-2 text-sm">
      <input
        type="checkbox"
        className="mt-0.5 size-4 accent-foreground"
        checked={draft.free}
        onChange={(ev) => setDraft({ ...draft, free: ev.target.checked })}
      />
      <span>
        <span className="block">确认免费（0 成本）</span>
        <span className="block text-xs text-muted-foreground">
          价格为空或 0 时，勾选后资产管理按免费计入（¥0.00）；不勾选则显示「未填成本」，不计入合计。不影响到期和续费。
        </span>
      </span>
    </label>
  )
}
