// Enhanced fork: asset records and the arithmetic over them. See
// custom/ASSETS.md.
//
// Every figure here is a normalised recurring amount: a $60 yearly plan is
// $5 a month although it is paid once a year. It is not cash flow and not a
// ledger. Cost is read from the node (price, currency, billing cycle), never
// stored twice; the record adds only what Monitor did not know.
//
// Relative imports with extensions, so `node` can run the tests directly.
import type { Node } from "./api.ts"
import { addMonths, cycleMonths } from "./format.ts"
import { needsRenewal } from "./renewal.ts"

export type Intent = "undecided" | "keep" | "watch" | "drop"

export type Recovery = {
  enabled: boolean
  amount: number
  currency: string
  cycle: string
  note: string
}

export type Service = { name: string; note: string }

export type Asset = {
  purposes: string[]
  important: boolean
  intent: Intent
  provider: string
  /** The node's price of 0 is a free plan, not one never entered. */
  free: boolean
  notes: string
  recovery: Recovery | null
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
  recovery: null,
  services: [],
}

/** The fields every figure is computed from. */
export type Core = Pick<Asset, "purposes" | "important" | "intent" | "provider" | "free" | "recovery">

/**
 * A record as GET /api/assets lists it: the free text, which only the editor
 * shows, is counted rather than sent, and GET /api/assets/{id} returns it whole.
 */
export type Listed = Core & { services: number; notes: boolean }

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

export const RECOVERY_CYCLES = [
  { key: "monthly", label: "每月" },
  { key: "quarterly", label: "每季" },
  { key: "semiannual", label: "每半年" },
  { key: "yearly", label: "每年" },
] as const

/** A stored record with every field present, whatever build wrote it. */
export function withDefaults(stored: Partial<Asset> | undefined): Asset {
  return { ...EMPTY_ASSET, ...stored, recovery: stored?.recovery ?? null, purposes: stored?.purposes ?? [], services: stored?.services ?? [] }
}

export const EMPTY_LISTED: Listed = { ...EMPTY_ASSET, services: 0, notes: false }

/** A listed record with every field present. */
export function listedWithDefaults(stored: Partial<Listed> | undefined): Listed {
  return { ...EMPTY_LISTED, ...stored, recovery: stored?.recovery ?? null, purposes: stored?.purposes ?? [] }
}

/** Half-up to cents, for display only. Sums are taken before rounding. */
export function round2(x: number): number {
  return Math.sign(x) * (Math.round((Math.abs(x) + Number.EPSILON) * 100) / 100)
}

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

/** Expected recovery per month, or null when none is configured or it is switched off. */
export function recoveryOf(asset: Pick<Asset, "recovery">): { monthly: number; currency: string } | null {
  const r = asset.recovery
  if (!r || !r.enabled || !(r.amount > 0)) return null
  const months = cycleMonths(r.cycle)
  if (!Number.isInteger(months) || months <= 0) return null
  return { monthly: r.amount / months, currency: r.currency }
}

/**
 * - none: nothing expected back
 * - full / partial: same currency, covering all or part of the cost
 * - mixed: different currencies, so no net or ratio without a rate
 * - nocost: something is expected back but the cost is unknown, one-off or unreadable
 */
export type RecoveryStatus = "none" | "full" | "partial" | "mixed" | "nocost"

export type Economics = {
  cost: Cost
  recovery: { monthly: number; currency: string } | null
  status: RecoveryStatus
  /** Cost minus recovery per month, in the cost's currency; negative is a net gain. */
  net: number | null
  /** Recovery over cost; null when the cost is 0 or the currencies differ. */
  ratio: number | null
}

export function economics(node: Billed, asset: Core): Economics {
  const cost = costOf(node, asset)
  const recovery = recoveryOf(asset)
  const known = cost.monthly !== null
  if (!recovery) return { cost, recovery, status: "none", net: cost.monthly, ratio: null }
  if (!known) return { cost, recovery, status: "nocost", net: null, ratio: null }
  if (recovery.currency !== cost.currency) return { cost, recovery, status: "mixed", net: null, ratio: null }
  const monthly = cost.monthly!
  return {
    cost,
    recovery,
    status: recovery.monthly >= monthly ? "full" : "partial",
    net: monthly - recovery.monthly,
    ratio: monthly > 0 ? recovery.monthly / monthly : null,
  }
}

export const STATUS_LABEL: Record<RecoveryStatus, string> = {
  none: "未回血",
  full: "已覆盖",
  partial: "部分回血",
  mixed: "币种不同",
  nocost: "成本未知",
}

export type CurrencyTotals = {
  currency: string
  cost: number
  recovery: number
  /** Per month; negative is a net gain. */
  net: number
  /** Recovery over cost in this currency; null with no cost in it. */
  coverage: number | null
  /** Monthly net of the nodes marked 到期不续 whose cost and recovery share this currency. */
  savings: number
  /** Nodes marked 到期不续 counted into `savings`. */
  dropping: number
}

export type Summary = {
  totals: CurrencyTotals[]
  counts: Record<RecoveryStatus | "unused" | "unclassified" | "important" | "drop" | "undecided" | CostState, number>
}

/**
 * Totals per currency, never converted between currencies. Only nodes whose
 * cost is known and recurring (or confirmed free) are summed, both sides: a
 * recovery beside an unknown cost would otherwise read as profit. Counts
 * cover every node.
 */
export function summarize(nodes: (Billed & Pick<Node, "id">)[], assets: Record<number, Core>): Summary {
  const by = new Map<string, CurrencyTotals>()
  const bucket = (currency: string) => {
    let t = by.get(currency)
    if (!t) by.set(currency, (t = { currency, cost: 0, recovery: 0, net: 0, coverage: null, savings: 0, dropping: 0 }))
    return t
  }
  const counts: Summary["counts"] = {
    none: 0, full: 0, partial: 0, mixed: 0, nocost: 0, unused: 0, unclassified: 0, important: 0, drop: 0, undecided: 0,
    recurring: 0, free: 0, unknown: 0, once: 0, unsupported: 0,
  }
  for (const node of nodes) {
    const asset = assets[node.id] ?? EMPTY_ASSET
    const e = economics(node, asset)
    counts[e.status]++
    counts[e.cost.state]++
    if (asset.purposes.length === 0) counts.unclassified++
    if (asset.purposes.includes(UNUSED)) counts.unused++
    if (asset.important) counts.important++
    if (asset.intent === "drop") counts.drop++
    if (asset.intent === "undecided" || asset.intent === "watch") counts.undecided++
    if (e.cost.monthly === null) continue
    bucket(e.cost.currency).cost += e.cost.monthly
    if (e.recovery) bucket(e.recovery.currency).recovery += e.recovery.monthly
    if (asset.intent === "drop" && e.net !== null) {
      const t = bucket(e.cost.currency)
      t.savings += e.net
      t.dropping++
    }
  }
  const totals = [...by.values()]
    .map((t) => ({ ...t, net: t.cost - t.recovery, coverage: t.cost > 0 ? t.recovery / t.cost : null }))
    .sort((a, b) => b.cost - a.cost || a.currency.localeCompare(b.currency))
  return { totals, counts }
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

const pad = (n: number) => String(n).padStart(2, "0")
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
    const asset = assets[node.id] ?? EMPTY_ASSET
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
