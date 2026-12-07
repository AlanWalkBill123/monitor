// Enhanced fork: asset records and the arithmetic over them. See
// custom/ASSETS.md.
//
// Two kinds of figure, never mixed:
// - normalised recurring amounts: a $60 yearly plan is $5 a month although it
//   is paid once a year (`economics`, `summarize`, `unify`);
// - calendar cash flow: what falls due, is expected or was received on a date
//   (`renewalsIn`, `collectionsIn`, the payments).
// Cost is read from the node (price, currency, billing cycle), never stored
// twice; the record adds only what Monitor did not know. Conversion uses the
// rates in `Rates`; a currency without one is reported missing, never
// converted 1:1 and never silently left out of a total that looks complete.
//
// Relative imports with extensions, so `node` can run the tests directly.
import type { Node } from "./api.ts"
import { addMonths, cycleMonths } from "./format.ts"
import { needsRenewal } from "./renewal.ts"

export type Intent = "undecided" | "keep" | "watch" | "drop"

export type Service = { name: string; note: string }

/** The node's main record, as GET /api/assets/{id} returns it. */
export type Asset = {
  purposes: string[]
  important: boolean
  intent: Intent
  provider: string
  /** The node's price of 0 is a free plan, not one never entered. */
  free: boolean
  notes: string
  services: Service[]
}

/** What a node without a stored record has: unclassified, undecided, nothing recovered. */
export const EMPTY_ASSET: Asset = {
  purposes: [],
  important: false,
  intent: "undecided",
  provider: "",
  free: false,
  notes: "",
  services: [],
}

// ---- recovery projects ----

export type ProjectStatus = "active" | "paused" | "ended"

export type Project = {
  /** Empty for a project not yet saved; the hub issues one. */
  id: string
  name: string
  counterparty: string
  amount: number
  currency: string
  cycle: string
  /** Next payment's due date; null is 需配置. */
  due: string | null
  /** The day of the month due dates return to, kept by the hub. */
  anchor: number | null
  /** Days of notice; null follows the hub-wide setting. */
  lead: number | null
  status: ProjectStatus
  notes: string
  /** The latest payment date, kept by the hub. */
  last_paid?: string | null
}

/** A project as the list carries it: notes counted, the last receipt's date added. */
export type ListedProject = Omit<Project, "notes"> & { notes: boolean; last_paid: string | null }

export type Payment = {
  id: string
  project: string
  project_name: string
  amount: number
  currency: string
  paid_on: string
  period_from: string
  period_to: string
  due_before: string
  anchor_before: number | null
  due_after: string
  note: string
  request: string
  recorded_at: number
  edited_at: number | null
}

export type Book = { version: number; projects: Project[]; payments: Payment[] }
export const EMPTY_BOOK: Book = { version: 0, projects: [], payments: [] }

export const PROJECT_STATUS: { key: ProjectStatus; label: string }[] = [
  { key: "active", label: "进行中" },
  { key: "paused", label: "已暂停" },
  { key: "ended", label: "已结束" },
]

/** The fields every figure is computed from: the main record and the node's projects. */
export type Core = Pick<Asset, "purposes" | "important" | "intent" | "provider" | "free"> & {
  projects: Pick<Project, "id" | "name" | "amount" | "currency" | "cycle" | "status" | "due" | "anchor" | "lead" | "counterparty">[]
}

/**
 * A node as GET /api/assets lists it: the free text, which only the editor
 * shows, is counted rather than sent, and the projects come beside it.
 */
export type Listed = Core & { services: number; notes: boolean; projects: ListedProject[]; version: number }

/** Set only by an administrator, and alone: the hub refuses it beside another purpose. */
export const UNUSED = "暂无用途"

export const PURPOSES = ["生产业务", "自用服务", "开发测试", "线路机", "中转机", "落地机", "出租", "共享转发", "备用资源", UNUSED]

export const INTENTS: { key: Intent; label: string }[] = [
  { key: "undecided", label: "未决定" },
  { key: "keep", label: "继续持有" },
  { key: "watch", label: "待观察" },
  { key: "drop", label: "到期不续" },
]
export const intentLabel = (i: Intent) => INTENTS.find((x) => x.key === i)?.label ?? i

/**
 * Due or overdue within the reminder window with no decision made yet: 未决定
 * or 待观察. What the overview asks the administrator to settle.
 */
export const pendingDecision = (n: Pick<Node, "expires_in">, asset: Pick<Asset, "intent">, days: number) =>
  needsRenewal(n, days) && (asset.intent === "undecided" || asset.intent === "watch")

/** Recovery intervals; any whole number of months from 1 to 120 is also accepted. */
export const RECOVERY_CYCLES = [
  { key: "monthly", label: "每月" },
  { key: "quarterly", label: "每季" },
  { key: "semiannual", label: "每半年" },
  { key: "yearly", label: "每年" },
] as const

export function recoveryCycleLabel(cycle: string): string {
  const named = RECOVERY_CYCLES.find((c) => c.key === cycle)
  if (named) return named.label
  const m = /^(\d+)m$/.exec(cycle)
  return m ? `每 ${m[1]} 个月` : cycle
}

/** A stored record with every field present, whatever build wrote it. */
export function withDefaults(stored: Partial<Asset> | undefined): Asset {
  return { ...EMPTY_ASSET, ...stored, purposes: stored?.purposes ?? [], services: stored?.services ?? [] }
}

export const EMPTY_LISTED: Listed = { ...EMPTY_ASSET, services: 0, notes: false, projects: [], version: 0 }

/** A listed record with every field present, its projects attached. */
export function listedWithDefaults(stored: Partial<Listed> | undefined, book?: { version: number; projects: ListedProject[] }): Listed {
  return { ...EMPTY_LISTED, ...stored, purposes: stored?.purposes ?? [], projects: book?.projects ?? [], version: book?.version ?? 0 }
}

/** Half-up to cents, for display only. Sums are taken before rounding. */
export function round2(x: number): number {
  return Math.sign(x) * (Math.round((Math.abs(x) + Number.EPSILON) * 100) / 100)
}

// ---- exchange rates ----

export type Manual = { from: string; to: string; rate: number; date: string }

export type FxConfig = { base: string; auto: boolean; manual: Manual[]; lead: number; notify: boolean }

/** GET /api/assets/config. */
export type FxState = {
  config: FxConfig
  rates: { provider: string; source: string; fetched_at: number; quotes: Record<string, { rate: number; date: string }> }
  attempt: { at: number; error: string }
}

/** What conversion needs: the base, the manual rates, the fetched ones (per euro), and today. */
export type Rates = {
  base: string
  manual: Manual[]
  quotes: Record<string, { rate: number; date: string }>
  provider: string
  today: string
}

export const DEFAULT_BASE = "CNY"
export const NO_RATES: Rates = { base: DEFAULT_BASE, manual: [], quotes: {}, provider: "", today: "1970-01-01" }

/**
 * A fetched rate older than this many days is shown as stale. Reference rates
 * are not published on weekends and holidays, so a few days is normal.
 */
export const STALE_DAYS = 7

export type Rate = {
  /** Units of the target per one unit of the source. */
  rate: number
  /** The date the rate was observed (fetched) or entered (manual). */
  date: string | null
  source: "same" | "manual" | "auto"
  stale: boolean
}

export function ratesFrom(fx: FxState | null, today: string): Rates {
  if (!fx) return { ...NO_RATES, today }
  return { base: fx.config.base, manual: fx.config.manual, quotes: fx.rates.quotes ?? {}, provider: fx.rates.provider, today }
}

const daysBetween = (a: string, b: string) => Math.round((Date.parse(b) - Date.parse(a)) / 86_400_000)

/**
 * How many `to` one `from` is worth. A manual rate wins over a fetched one,
 * either way round; a fetched pair is crossed through the euro and dated by
 * the older of its two rates. Null when neither exists: never 1.
 */
export function rateOf(r: Rates, from: string, to: string = r.base): Rate | null {
  if (from === to) return { rate: 1, date: null, source: "same", stale: false }
  const direct = r.manual.find((m) => m.from === from && m.to === to)
  if (direct) return { rate: direct.rate, date: direct.date, source: "manual", stale: false }
  const inverse = r.manual.find((m) => m.from === to && m.to === from)
  if (inverse) return { rate: 1 / inverse.rate, date: inverse.date, source: "manual", stale: false }
  const a = r.quotes[from]
  const b = r.quotes[to]
  if (!a || !b || !(a.rate > 0) || !(b.rate > 0)) return null
  const date = a.date < b.date ? a.date : b.date
  return { rate: b.rate / a.rate, date, source: "auto", stale: daysBetween(date, r.today) > STALE_DAYS }
}

/** `amount` in the base currency, or null without a rate. Unrounded. */
export function convert(r: Rates, amount: number, currency: string): number | null {
  const rate = rateOf(r, currency)
  return rate ? amount * rate.rate : null
}

// ---- normalised recurring figures ----

export type CostState = "recurring" | "free" | "unknown" | "once" | "unsupported"

export type Cost = { state: CostState; currency: string; /** Monthly equivalent; null unless recurring or free. */ monthly: number | null }

type Billed = Pick<Node, "price" | "currency" | "billing_cycle">

/**
 * A node's recurring cost per month. A price of 0 is free only when the record
 * says so; otherwise it is unknown, and kept out of every total rather than
 * counted as nothing.
 */
export function costOf(node: Billed, asset: Pick<Asset, "free">): Cost {
  const currency = node.currency
  const months = cycleMonths(node.billing_cycle)
  if (!(node.price > 0)) return { state: asset.free ? "free" : "unknown", currency, monthly: asset.free ? 0 : null }
  if (months === 0) return { state: "once", currency, monthly: null }
  if (!Number.isInteger(months) || months < 0) return { state: "unsupported", currency, monthly: null }
  return { state: "recurring", currency, monthly: node.price / months }
}

export type RecoveryLine = { project: string; name: string; monthly: number; currency: string }

/** Each active project's expected recovery per month. Paused and ended projects expect nothing. */
export function recoveryLines(asset: Pick<Core, "projects">): RecoveryLine[] {
  const out: RecoveryLine[] = []
  for (const p of asset.projects) {
    if (p.status !== "active" || !(p.amount > 0)) continue
    const months = cycleMonths(p.cycle)
    if (!Number.isInteger(months) || months <= 0) continue
    out.push({ project: p.id, name: p.name, monthly: p.amount / months, currency: p.currency })
  }
  return out
}

/** The expected recovery per month when every active project uses one currency; null otherwise or with none. */
export function recoveryOf(asset: Pick<Core, "projects">): { monthly: number; currency: string } | null {
  const lines = recoveryLines(asset)
  if (lines.length === 0) return null
  const currency = lines[0].currency
  if (lines.some((l) => l.currency !== currency)) return null
  return { monthly: lines.reduce((s, l) => s + l.monthly, 0), currency }
}

/**
 * - none: nothing expected back
 * - full / partial: covering all or part of the cost
 * - norate: a currency involved has no exchange rate, so no net or ratio
 * - nocost: something is expected back but the cost is unknown, one-off or unreadable
 */
export type RecoveryStatus = "none" | "full" | "partial" | "norate" | "nocost"

export type Economics = {
  cost: Cost
  lines: RecoveryLine[]
  /** Monthly cost in the base currency; null when unknown or without a rate. */
  costBase: number | null
  /** Monthly expected recovery in the base currency; null when some line has no rate. */
  recoveryBase: number | null
  /** Recovery in its own currency when there is only one. */
  recovery: { monthly: number; currency: string } | null
  status: RecoveryStatus
  /** Cost minus recovery per month in the base currency; negative is a net gain. */
  net: number | null
  /** Recovery over cost; null when the cost is 0 or a rate is missing. */
  ratio: number | null
  /** Currencies this node needs a rate for and has none. */
  missing: string[]
}

export function economics(node: Billed, asset: Core, r: Rates): Economics {
  const cost = costOf(node, asset)
  const lines = recoveryLines(asset)
  const recovery = recoveryOf(asset)
  const missing = new Set<string>()
  const toBase = (amount: number, currency: string) => {
    const v = convert(r, amount, currency)
    if (v === null) missing.add(currency)
    return v
  }
  // Zero is zero in every currency: a free node needs no rate.
  const costBase = cost.monthly === null ? null : cost.monthly === 0 ? 0 : toBase(cost.monthly, cost.currency)
  const parts = lines.map((l) => toBase(l.monthly, l.currency))
  const recoveryBase = parts.some((v) => v === null) ? null : parts.reduce<number>((s, v) => s + v!, 0)
  const base = { cost, lines, costBase, recoveryBase, recovery, missing: [...missing].sort() }
  if (lines.length === 0) return { ...base, status: "none", net: costBase, ratio: null }
  if (cost.monthly === null) return { ...base, status: "nocost", net: null, ratio: null }
  // One currency on both sides: the ratio needs no rate and is exact.
  if (recovery && recovery.currency === cost.currency) {
    const ratio = cost.monthly > 0 ? recovery.monthly / cost.monthly : null
    const status = recovery.monthly >= cost.monthly ? "full" : "partial"
    return { ...base, status, net: costBase === null ? null : costBase - recoveryBase!, ratio }
  }
  if (costBase === null || recoveryBase === null) return { ...base, status: "norate", net: null, ratio: null }
  return {
    ...base,
    status: recoveryBase >= costBase ? "full" : "partial",
    net: costBase - recoveryBase,
    ratio: costBase > 0 ? recoveryBase / costBase : null,
  }
}

export const STATUS_LABEL: Record<RecoveryStatus, string> = {
  none: "未回血",
  full: "已覆盖",
  partial: "部分回血",
  norate: "缺少汇率",
  nocost: "成本未知",
}

/** Totals in one original currency, never converted. Secondary to `Unified`. */
export type CurrencyTotals = {
  currency: string
  cost: number
  recovery: number
  /** Per month; negative is a net gain. */
  net: number
  /** Recovery over cost in this currency; null with no cost in it. */
  coverage: number | null
}

/** Totals in the base currency. */
export type Unified = {
  base: string
  cost: number
  recovery: number
  /** Per month; negative is a net gain. */
  net: number
  coverage: number | null
  /** Monthly net of the nodes marked 到期不续 that can be converted. */
  savings: number
  dropping: number
  /** Nodes whose cost is in `cost`. */
  counted: number
  /** Per currency without a rate: how many nodes' cost or recovery it kept out. */
  missing: { currency: string; nodes: number }[]
  /** The rates the totals used, other than the base itself. */
  used: { currency: string; rate: Rate }[]
}

export type Summary = {
  unified: Unified
  totals: CurrencyTotals[]
  counts: Record<RecoveryStatus | "unused" | "unclassified" | "important" | "drop" | "undecided" | CostState | "unset", number>
}

/**
 * Totals in the base currency, with the per-currency totals beside them.
 * Only nodes whose cost is known and recurring (or confirmed free) are summed,
 * both sides: a recovery beside an unknown cost would otherwise read as
 * profit. A node whose cost has no rate is kept out of the unified totals and
 * named in `missing`; so is a recovery line without one. Counts cover every
 * node.
 */
export function summarize(nodes: (Billed & Pick<Node, "id">)[], assets: Record<number, Core>, r: Rates): Summary {
  const by = new Map<string, CurrencyTotals>()
  const bucket = (currency: string) => {
    let t = by.get(currency)
    if (!t) by.set(currency, (t = { currency, cost: 0, recovery: 0, net: 0, coverage: null }))
    return t
  }
  const counts: Summary["counts"] = {
    none: 0, full: 0, partial: 0, norate: 0, nocost: 0, unused: 0, unclassified: 0, important: 0, drop: 0, undecided: 0,
    recurring: 0, free: 0, unknown: 0, once: 0, unsupported: 0, unset: 0,
  }
  const u: Unified = { base: r.base, cost: 0, recovery: 0, net: 0, coverage: null, savings: 0, dropping: 0, counted: 0, missing: [], used: [] }
  const missing = new Map<string, Set<number>>()
  const used = new Map<string, Rate>()
  const note = (currency: string, id: number) => {
    const rate = rateOf(r, currency)
    if (rate) {
      if (rate.source !== "same") used.set(currency, rate)
    } else {
      missing.set(currency, (missing.get(currency) ?? new Set()).add(id))
    }
    return rate
  }
  for (const node of nodes) {
    const asset = assets[node.id] ?? EMPTY_LISTED
    const e = economics(node, asset, r)
    counts[e.status]++
    counts[e.cost.state]++
    if (asset.purposes.length === 0) counts.unclassified++
    if (asset.purposes.includes(UNUSED)) counts.unused++
    if (asset.important) counts.important++
    if (asset.intent === "drop") counts.drop++
    if (asset.intent === "undecided" || asset.intent === "watch") counts.undecided++
    counts.unset += asset.projects.filter((p) => p.status === "active" && !p.due).length
    if (e.cost.monthly === null) continue
    bucket(e.cost.currency).cost += e.cost.monthly
    for (const l of e.lines) bucket(l.currency).recovery += l.monthly
    const costRate = e.cost.monthly === 0 ? { rate: 0 } : note(e.cost.currency, node.id)
    if (!costRate) continue
    u.cost += e.cost.monthly * costRate.rate
    u.counted++
    for (const l of e.lines) {
      const rate = note(l.currency, node.id)
      if (rate) u.recovery += l.monthly * rate.rate
    }
    if (asset.intent === "drop" && e.net !== null) {
      u.savings += e.net
      u.dropping++
    }
  }
  u.net = u.cost - u.recovery
  u.coverage = u.cost > 0 ? u.recovery / u.cost : null
  u.missing = [...missing].map(([currency, ids]) => ({ currency, nodes: ids.size })).sort((a, b) => a.currency.localeCompare(b.currency))
  u.used = [...used].map(([currency, rate]) => ({ currency, rate })).sort((a, b) => a.currency.localeCompare(b.currency))
  const totals = [...by.values()]
    .map((t) => ({ ...t, net: t.cost - t.recovery, coverage: t.cost > 0 ? t.recovery / t.cost : null }))
    .sort((a, b) => b.cost - a.cost || a.currency.localeCompare(b.currency))
  return { unified: u, totals, counts }
}

// ---- collections: due dates, reminders, outstanding periods ----

const pad = (n: number) => String(n).padStart(2, "0")

/**
 * `due` plus `months`, on the `anchor` day or the month's last day when it is
 * shorter: 01-31 → 02-28 (02-29 in a leap year) → 03-31. Unlike `addMonths`,
 * which clamps for good, a collection returns to its agreed day; the hub's
 * `recovery::step` is the same rule.
 */
export function stepDue(due: string, months: number, anchor: number | null): string {
  const [y, m, d] = due.split("-").map(Number)
  const day = anchor ?? d
  const at = new Date(0)
  at.setUTCFullYear(y, m - 1 + months + 1, 0)
  at.setUTCDate(Math.min(day, at.getUTCDate()))
  return at.toISOString().slice(0, 10)
}

/** The project's due date and the days left until it, negative when overdue. */
export type Collection = {
  node: Pick<Node, "id" | "name">
  project: ListedProject
  due: string
  left: number
  /** Due dates that have passed unconfirmed, this one included. */
  periods: number
}

/** Due dates of a project from its next one that are before `today`: what is outstanding. */
export function overduePeriods(p: Pick<Project, "due" | "cycle" | "anchor">, today: string): number {
  if (!p.due) return 0
  const months = cycleMonths(p.cycle)
  if (!Number.isInteger(months) || months <= 0) return p.due < today ? 1 : 0
  let n = 0
  for (let date = p.due; date < today && n < 1200; date = stepDue(date, months, p.anchor)) n++
  return n
}

/**
 * Active projects within their reminder window or overdue, most urgent
 * first. Overdue ones stay until confirmed or edited: nothing drops them.
 */
export function collections(nodes: Pick<Node, "id" | "name">[], assets: Record<number, Pick<Listed, "projects">>, today: string, lead: number): Collection[] {
  const out: Collection[] = []
  for (const node of nodes) {
    for (const project of assets[node.id]?.projects ?? []) {
      if (project.status !== "active" || !project.due) continue
      const left = daysBetween(today, project.due)
      if (left > (project.lead ?? lead)) continue
      out.push({ node: { id: node.id, name: node.name }, project, due: project.due, left, periods: overduePeriods(project, today) })
    }
  }
  return out.sort((a, b) => a.due.localeCompare(b.due) || a.node.name.localeCompare(b.node.name, "zh-CN") || a.project.name.localeCompare(b.project.name, "zh-CN"))
}

/** What the 已收款 dialog proposes: the project's amount, today, one period, the next due date. */
export function receiptDefaults(p: Pick<Project, "due" | "cycle" | "anchor" | "amount" | "currency">, today: string) {
  const months = cycleMonths(p.cycle)
  const next = p.due && Number.isInteger(months) && months > 0 ? stepDue(p.due, months, p.anchor) : ""
  return { amount: p.amount, currency: p.currency, paid_on: today, period_from: p.due ?? "", period_to: next, next_due: next }
}

/** A key for one confirmation, kept for the dialog's life: a second click sends the same one. */
export function requestKey(): string {
  const bytes = new Uint8Array(12)
  crypto.getRandomValues(bytes)
  return `req-${[...bytes].map((b) => b.toString(16).padStart(2, "0")).join("")}`
}

/** Today in the browser's calendar, YYYY-MM-DD. */
export function today(): string {
  const d = new Date()
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}

// ---- renewal calendar ----

export type Due = {
  node: Pick<Node, "id" | "name">
  date: string
  /** Projected from the billing cycle rather than the node's stored date. */
  projected: boolean
  /** Marked 到期不续: the stored date only, never projected. */
  drop: boolean
  /** A one-off plan's end: nothing is renewed on it. */
  once: boolean
  /** One cycle's price, what is paid that day; null when the cost is not known. */
  amount: number | null
  currency: string
}

/** Last day of `month` (1–12), YYYY-MM-DD. */
export function monthEnd(year: number, month: number): string {
  const at = new Date(0)
  at.setUTCFullYear(year, month, 0)
  return at.toISOString().slice(0, 10)
}

export const monthStart = (year: number, month: number) => `${String(year).padStart(4, "0")}-${pad(month)}-01`

/**
 * Renewal dates falling in one month. The first is the node's stored expiry;
 * later ones step one cycle at a time with `addMonths`, the step the 续期 and
 * 已续费 buttons take, so a projection lands where renewing would put it,
 * month-end clamping included. Dates before the stored expiry are never
 * invented.
 */
export function renewalsIn(
  nodes: (Billed & Pick<Node, "id" | "name" | "expires_at">)[],
  assets: Record<number, Core>,
  year: number,
  month: number,
): Due[] {
  const from = monthStart(year, month)
  const to = monthEnd(year, month)
  const out: Due[] = []
  for (const node of nodes) {
    if (!node.expires_at) continue
    const asset = assets[node.id] ?? EMPTY_LISTED
    const cost = costOf(node, asset)
    const drop = asset.intent === "drop"
    const months = cycleMonths(node.billing_cycle)
    const once = months === 0
    const amount = cost.state === "recurring" ? node.price : cost.state === "free" ? 0 : null
    const steps = drop || once || !Number.isInteger(months) || months <= 0 ? 0 : 1200
    let date = node.expires_at
    for (let i = 0; i <= steps && date <= to; i++) {
      if (date >= from) out.push({ node: { id: node.id, name: node.name }, date, projected: i > 0, drop, once, amount: once ? null : amount, currency: node.currency })
      if (i < steps) date = addMonths(date, months)
    }
  }
  return out.sort((a, b) => a.date.localeCompare(b.date) || a.node.name.localeCompare(b.node.name, "zh-CN") || a.node.id - b.node.id)
}

/** What a month's renewals cost, per currency, without 不续 and one-off ends; and how many have no known price. */
export function monthTotals(dues: Due[]): { sums: { currency: string; amount: number; count: number }[]; unknown: number; dropping: number } {
  const sums = new Map<string, { currency: string; amount: number; count: number }>()
  let unknown = 0
  let dropping = 0
  for (const d of dues) {
    if (d.drop) {
      dropping++
      continue
    }
    if (d.once) continue
    if (d.amount === null) {
      unknown++
      continue
    }
    const s = sums.get(d.currency) ?? { currency: d.currency, amount: 0, count: 0 }
    s.amount += d.amount
    s.count++
    sums.set(d.currency, s)
  }
  return { sums: [...sums.values()].sort((a, b) => b.amount - a.amount), unknown, dropping }
}

// ---- cash-flow calendar: collections expected and received ----

export type Expected = {
  node: Pick<Node, "id" | "name">
  project: ListedProject
  date: string
  /** Stepped from the stored due date rather than stored. */
  projected: boolean
  /** Before today and unconfirmed. */
  overdue: boolean
  amount: number
  currency: string
}

/** A payment as GET /api/assets/payments lists it. */
export type Received = Pick<Payment, "id" | "project" | "project_name" | "amount" | "currency" | "paid_on" | "period_from" | "period_to"> & { node: number }

/**
 * Collections expected in one month from active projects: the stored due date,
 * then one interval at a time on the project's anchor day. Every due date
 * before `today` is overdue, the stored one and any after it alike: none is
 * dropped or assumed paid. Paused and ended projects expect nothing.
 */
export function collectionsIn(
  nodes: Pick<Node, "id" | "name">[],
  assets: Record<number, Pick<Listed, "projects">>,
  year: number,
  month: number,
  todayIs: string,
): Expected[] {
  const from = monthStart(year, month)
  const to = monthEnd(year, month)
  const out: Expected[] = []
  for (const node of nodes) {
    for (const p of assets[node.id]?.projects ?? []) {
      if (p.status !== "active" || !p.due) continue
      const months = cycleMonths(p.cycle)
      const steps = Number.isInteger(months) && months > 0 ? 1200 : 0
      let date = p.due
      for (let i = 0; i <= steps && date <= to; i++) {
        if (date >= from) {
          out.push({ node: { id: node.id, name: node.name }, project: p, date, projected: i > 0, overdue: date < todayIs, amount: p.amount, currency: p.currency })
        }
        if (i < steps) date = stepDue(date, months, p.anchor)
      }
    }
  }
  return out.sort((a, b) => a.date.localeCompare(b.date) || a.node.name.localeCompare(b.node.name, "zh-CN"))
}

/**
 * A sum in the base currency of amounts in any currency. Amounts without a
 * rate are left out and their currencies named; unknown amounts are counted.
 * The caller shows the total as incomplete whenever either is non-empty.
 */
export function sumIn(r: Rates, items: { amount: number | null; currency: string }[]): { total: number; missing: string[]; unknown: number; count: number } {
  let total = 0
  let unknown = 0
  let count = 0
  const missing = new Set<string>()
  for (const it of items) {
    if (it.amount === null) {
      unknown++
      continue
    }
    const v = convert(r, it.amount, it.currency)
    if (v === null) missing.add(it.currency)
    else {
      total += v
      count++
    }
  }
  return { total, missing: [...missing].sort(), unknown, count }
}
