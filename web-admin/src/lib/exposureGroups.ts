// Enhanced fork (exposure UX v2): how 暴露面监控 groups and labels what was
// observed, kept apart from the page so it can be tested. Presentation only:
// nothing here changes an endpoint's identity, its baseline entry, its
// confirmation or what is notified. Each grouped row keeps its raw members,
// and every member keeps its own status.
import { reliable, type BaselineRow, type EndpointRow, type Hint } from "./exposure.ts"

export type ViewPrefs = {
  hide_loopback: boolean; collapse_link_local: boolean; merge_families: boolean; identify_services: boolean
  suggest_notes: boolean; aggregate_history: boolean; collapse_absent: boolean
}

export const DEFAULT_VIEW: ViewPrefs = {
  hide_loopback: true, collapse_link_local: true, merge_families: true, identify_services: true,
  suggest_notes: true, aggregate_history: true, collapse_absent: true,
}

/** The socket families of `rows`, as one label. Observed families, never reachability. */
export function familyLabel(rows: { family: string }[]): string {
  const v4 = rows.some((r) => r.family === "ipv4")
  const v6 = rows.some((r) => r.family === "ipv6")
  return v4 && v6 ? "IPv4 + IPv6" : v6 ? "IPv6" : "IPv4"
}

export type Section = "attention" | "pending" | "business" | "private" | "os" | "link_local" | "loopback"

/** Most severe first: a group takes the first section any member is in. */
export const SECTIONS: { id: Section; title: string; hint: string }[] = [
  { id: "attention", title: "需要关注", hint: "已确认、不在预期基线中、不只在本机：请确认是否预期" },
  { id: "pending", title: "待确认与临时端点", hint: "只出现过一次，或临时端口范围内的 UDP；确认前不会通知，也不算非预期" },
  { id: "business", title: "业务与敏感服务", hint: "未识别的服务，以及远程管理、文件共享、数据库、Web 等" },
  { id: "private", title: "内网与组网", hint: "只绑定在内网或组网地址上；不等于安全" },
  { id: "os", title: "常见系统服务", hint: "按端口推测的系统服务（DHCP、NTP、mDNS 等）；推测不等于可信" },
  { id: "link_local", title: "链路本地", hint: "fe80::/10 与 169.254/16，仅同一链路可达" },
  { id: "loopback", title: "仅本机", hint: "绑定在 127.0.0.0/8 或 ::1，外部无法直接连接" },
]

const RANK: Record<Section, number> = Object.fromEntries(SECTIONS.map((s, i) => [s.id, i])) as Record<Section, number>

/** The suggestion, unless the preference turned suggestions off. */
export const hintOf = (h: Hint | null | undefined, p: ViewPrefs) => (p.identify_services ? h ?? null : null)

/** A confirmed endpoint outside the baseline and not loopback-only: the summary's `attention`. */
export const unexpected = (e: EndpointRow) => e.confirmed && !e.expected && e.class !== "loopback"

/** The one section a raw endpoint belongs to. */
export function sectionOf(e: EndpointRow, p: ViewPrefs): Section {
  if (unexpected(e)) return "attention"
  if (!e.confirmed) return "pending"
  if (e.class === "loopback") return "loopback"
  if (e.class === "link_local") return "link_local"
  const h = hintOf(e.service, p)
  if (h?.group === "os") return "os"
  if ((e.class === "private" || e.class === "overlay") && h?.group !== "sensitive") return "private"
  return "business"
}

export type Group<T> = {
  id: string; proto: string; port: number; class: string; family: string
  hint: Hint | null; members: T[]
}

/**
 * Members merge only when protocol, port, binding scope and suggested
 * service all agree: 0.0.0.0:443 with [::]:443, never 127.0.0.1:53 with
 * [::]:53, and never two scopes. Off, every raw endpoint is its own row.
 */
export function groupKey(e: { key: string; proto: string; port: number; class: string; service?: Hint | null }, p: ViewPrefs): string {
  if (!p.merge_families) return e.key
  return `${e.proto}|${e.port}|${e.class}|${e.service?.name ?? ""}`
}

export function groupBy<T extends { key: string; proto: string; port: number; class: string; family: string; service?: Hint | null }>(rows: T[], p: ViewPrefs): Group<T>[] {
  const out = new Map<string, Group<T>>()
  for (const r of rows) {
    const id = groupKey(r, p)
    const g = out.get(id)
    if (g) g.members.push(r)
    else out.set(id, { id, proto: r.proto, port: r.port, class: r.class, family: "", hint: hintOf(r.service, p), members: [r] })
  }
  for (const g of out.values()) {
    g.family = familyLabel(g.members)
    g.members.sort((a, b) => a.family.localeCompare(b.family) || a.key.localeCompare(b.key))
  }
  return [...out.values()].sort((a, b) => a.port - b.port || a.proto.localeCompare(b.proto) || a.class.localeCompare(b.class))
}

export type ObservedGroup = Group<EndpointRow> & { section: Section; anomalies: number }

/** The current observations by section; a group sits in its most severe member's section. */
export function observed(rows: EndpointRow[], p: ViewPrefs): Map<Section, ObservedGroup[]> {
  const by = new Map<Section, ObservedGroup[]>(SECTIONS.map((s) => [s.id, []]))
  for (const g of groupBy(rows, p)) {
    const section = g.members.map((m) => sectionOf(m, p)).reduce((a, b) => (RANK[a] <= RANK[b] ? a : b))
    by.get(section)!.push({ ...g, section, anomalies: g.members.filter(unexpected).length })
  }
  return by
}

/** Whether a section starts folded: system services, link-local and loopback, by preference. */
export function folded(s: Section, p: ViewPrefs): boolean {
  if (s === "os") return true
  if (s === "link_local") return p.collapse_link_local
  if (s === "loopback") return p.hide_loopback
  return false
}

export type Filters = { proto: string; family: string; scope: string; ident: string; baseline: string }
export const NO_FILTER: Filters = { proto: "all", family: "all", scope: "all", ident: "all", baseline: "all" }

/** Whether one raw endpoint passes the filters (applied before grouping). */
export function passes(e: EndpointRow, f: Filters, p: ViewPrefs): boolean {
  if (f.proto !== "all" && e.proto !== f.proto) return false
  if (f.family !== "all" && e.family !== f.family) return false
  if (f.scope !== "all" && e.class !== f.scope) return false
  const h = hintOf(e.service, p)
  if (f.ident === "known" && !h) return false
  if (f.ident === "unknown" && h) return false
  if (f.baseline === "expected" && !e.expected) return false
  if (f.baseline === "unexpected" && e.expected) return false
  return true
}

export type BaselineSection = "missing_required" | "present" | "absent"

/**
 * A baseline entry's section. Missing (required or not) is only claimed from
 * a complete collection; otherwise it is listed with the present ones, whose
 * presence column says "unknown".
 */
export function baselineSection(b: BaselineRow, state: string): BaselineSection {
  if (b.present || !reliable(state)) return "present"
  return b.required ? "missing_required" : "absent"
}

/** Missing required endpoints, for the banner on every tab: only from a complete collection. */
export const missingRequired = (rows: BaselineRow[], state: string) => rows.filter((b) => baselineSection(b, state) === "missing_required")

/**
 * The notes a "apply suggestions" batch would write: only for entries with a
 * suggestion, and only where there is no note unless overwriting was chosen.
 */
export function suggestedNotes(rows: BaselineRow[], overwrite: boolean): Record<string, string> {
  const out: Record<string, string> = {}
  for (const b of rows) {
    if (!b.service) continue
    if (b.note.trim() && !overwrite) continue
    if (b.note === b.service.name) continue
    out[b.key] = b.service.name
  }
  return out
}

/** What a batch would touch, for the preview. */
export function preview(keys: string[], rows: BaselineRow[]): { count: number; required: number } {
  const set = new Set(keys)
  return { count: set.size, required: rows.filter((b) => set.has(b.key) && b.required).length }
}

// ---- the overview ----

export type NodeLike = {
  supported: boolean; enabled: boolean; state: string; initialized: boolean; reviewed: boolean
  counts: { attention?: number; unexpected: number; missing_required: number }
}

/** Collection on: the only nodes whose counts mean anything. */
export const monitored = (n: NodeLike) => n.supported && n.enabled

/** Confirmed unexpected endpoints, counted only from an accepted (ok or partial) collection. */
export const attentionOf = (n: NodeLike) =>
  monitored(n) && (n.state === "ok" || n.state === "partial") ? n.counts.attention ?? n.counts.unexpected : 0

/** Missing required endpoints, counted only from a complete collection. */
export const missingOf = (n: NodeLike) => (monitored(n) && n.state === "ok" ? n.counts.missing_required : 0)

export const needsReview = (n: NodeLike) => monitored(n) && n.initialized && !n.reviewed

export const collectionProblem = (n: NodeLike) => monitored(n) && n.state !== "ok"

/** 0 first: anomalies, missing required, review, collection problems, normal; unmonitored last. */
export function priority(n: NodeLike): number {
  if (!monitored(n)) return 9
  if (attentionOf(n) > 0) return 0
  if (missingOf(n) > 0) return 1
  if (needsReview(n)) return 2
  if (collectionProblem(n)) return 3
  return 4
}
