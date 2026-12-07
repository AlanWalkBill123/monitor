// Enhanced fork: 网络分析. Rule-based, independent quality indicators over the
// probe statistics of src/network.rs, each with its reason. See
// custom/NETWORK.md. Nothing here changes a probe, a route or a node.
import type { Node } from "./api.ts"

export type NetStats = {
  attempts: number
  answered: number
  failed: number
  fail_rate: number | null
  min: number | null
  max: number | null
  p50: number | null
  p50_exact: boolean
  mean: number | null
  p95: number | null
  spread: number | null
  /** Single results only: answers ≥ P50 + max(spike_ms, P50). */
  spikes?: number | null
  hourly_p95: number | null
  expected: number | null
  coverage: number | null
  online_minutes: number
  slice_minutes: number
  first: number | null
  last: number | null
}

export type NodeResult = {
  all: NetStats
  peak: NetStats
  off: NetStats
  cmp_hourly: boolean
  cmp_available: boolean
  recent: NetStats
  previous: NetStats
  recent_peak: NetStats
  previous_peak: NetStats
  series_since: number | null
  approximate: boolean
  /** Local dates with this node's own peak degradation. */
  peak_days?: string[]
  /** Local dates of this window worse than the previous window. */
  decline_days?: string[]
}

export type Change = { at: number; target: string; interval: number; detected?: boolean }
export type Target = { id: number; name: string; target: string; interval: number; nodes: number[]; family: "v4" | "v6" | "name"; changes: Change[] }

export type NetWindow = { days: number; since: number; now: number; resolution: "result" | "hour"; kept_days: number; retention_days: number; beyond_retention: boolean }

export type NetConfig = {
  peak_start: number
  peak_end: number
  min_coverage: number
  min_samples: number
  min_period_samples: number
  fail_rate: number
  fail_min: number
  spread_ms: number
  spread_ratio: number
  degrade_ms: number
  degrade_ratio: number
  degrade_fail_pp: number
  shared_min_nodes: number
  spike_ms: number
  spike_share: number
}

/** The hub's defaults (`network::Config::default`). */
export const DEFAULT_NET_CONFIG: NetConfig = {
  peak_start: 19,
  peak_end: 23,
  min_coverage: 60,
  min_samples: 100,
  min_period_samples: 30,
  fail_rate: 2,
  fail_min: 5,
  spread_ms: 20,
  spread_ratio: 50,
  degrade_ms: 15,
  degrade_ratio: 20,
  degrade_fail_pp: 2,
  shared_min_nodes: 3,
  spike_ms: 50,
  spike_share: 1,
}

export const NET_RANGES = [
  { key: "24h", label: "24 小时" },
  { key: "7d", label: "7 天" },
  { key: "30d", label: "30 天" },
  { key: "90d", label: "90 天" },
] as const
export type NetRange = (typeof NET_RANGES)[number]["key"]

export type Period = "all" | "peak" | "off"
export const PERIODS: { key: Period; label: string }[] = [
  { key: "all", label: "全天" },
  { key: "peak", label: "高峰" },
  { key: "off", label: "非高峰" },
]

export type Flag = "stable" | "limited" | "volatile" | "failures" | "peak" | "decline" | "insufficient"

export const FLAG_LABEL: Record<Flag, string> = {
  stable: "表现稳定",
  limited: "未见异常（证据有限）",
  volatile: "延迟波动较大",
  failures: "连接失败较多",
  peak: "晚高峰劣化",
  decline: "近期质量下降",
  insufficient: "数据不足",
}

export const FAMILY_LABEL: Record<Target["family"], string> = { v4: "IPv4", v6: "IPv6", name: "域名" }

export const ms = (v: number | null | undefined) => (v === null || v === undefined ? "—" : `${v < 10 ? v.toFixed(1) : Math.round(v)} ms`)
export const pct = (v: number | null | undefined, digits = 1) => (v === null || v === undefined ? "—" : `${v.toFixed(digits)}%`)

export function peakLabel(c: Pick<NetConfig, "peak_start" | "peak_end">): string {
  return `${String(c.peak_start).padStart(2, "0")}:00–${String(c.peak_end % 24).padStart(2, "0")}:00`
}

/** Whether a slice has enough recorded attempts and coverage to judge. */
export function enough(s: NetStats, c: NetConfig, min = c.min_samples): boolean {
  return s.attempts >= min && (s.coverage ?? 0) >= c.min_coverage
}

/** Whether one P50 is worse than another by both the absolute and the relative threshold. */
export function worse(now: number | null, before: number | null, c: NetConfig): { ms: number; pct: number } | null {
  if (now === null || before === null) return null
  const d = now - before
  const r = before > 0 ? (d / before) * 100 : Infinity
  return d >= c.degrade_ms && r >= c.degrade_ratio ? { ms: d, pct: r } : null
}

export type NetAssessment = { flags: Flag[]; reasons: string[]; sufficient: boolean }

/**
 * Independent indicators for one node and probe in one period. A high but
 * steady latency is never "unstable": variability is judged by the spread
 * against both an absolute and a relative threshold, so a distant node is not
 * penalised for its distance.
 */
export function assessNet(r: NodeResult, period: Period, c: NetConfig, interval: number): NetAssessment {
  const s = r[period]
  const flags: Flag[] = []
  const reasons: string[] = []
  const sufficient = enough(s, c)
  if (!sufficient) {
    flags.push("insufficient")
    reasons.push(s.attempts === 0
      ? "所选范围内没有探测记录。"
      : `探测记录不足（${s.attempts} 次，覆盖 ${pct(s.coverage, 0)}；需要至少 ${c.min_samples} 次且覆盖 ≥ ${c.min_coverage}%），暂不判断。`)
  }
  const onlineShare = s.slice_minutes > 0 ? (s.online_minutes / s.slice_minutes) * 100 : null
  const expectedOnline = interval > 0 ? (s.online_minutes * 60) / interval : null
  if (onlineShare !== null && onlineShare < 90 && s.slice_minutes > 0) {
    reasons.push(`节点在线约 ${pct(Math.min(100, onlineShare), 0)} 的时间；离线时段没有探测，不算失败也不算成功。`)
  }
  if (expectedOnline !== null && expectedOnline >= 10 && s.attempts < expectedOnline * 0.8) {
    reasons.push(`节点在线期间约 ${pct(Math.max(0, 100 - (s.attempts / expectedOnline) * 100), 0)} 的探测轮次没有记录（如解析超过 900 ms、探测分配变动或结果丢失），这些轮次不计入失败率。`)
  }
  if (s.attempts > 0 && s.fail_rate !== null && s.fail_rate >= c.fail_rate && s.failed >= c.fail_min) {
    flags.push("failures")
    reasons.push(`TCP 连接失败 ${s.failed}/${s.attempts} 次（${pct(s.fail_rate, 2)}）：900 ms 内没有完成握手或无法解析，不等同于丢包。`)
  }
  // Peak against off-peak, each with enough of its own.
  if (period === "all" && enough(r.peak, c, c.min_period_samples) && enough(r.off, c, c.min_period_samples)) {
    const lat = worse(r.peak.p50, r.off.p50, c)
    // The tail: a P95 rise with a steady P50 is degradation too.
    const tail = r.peak.p50_exact ? worse(r.peak.p95, r.off.p95, c) : null
    const fail = r.peak.fail_rate !== null && r.off.fail_rate !== null && r.peak.fail_rate - r.off.fail_rate >= c.degrade_fail_pp && r.peak.failed >= c.fail_min
    if (lat || tail || fail) {
      flags.push("peak")
      const parts = []
      if (lat) parts.push(`P50 从 ${ms(r.off.p50)} 升到 ${ms(r.peak.p50)}（+${ms(lat.ms)}，+${Math.round(lat.pct)}%）`)
      if (tail) parts.push(`P95 从 ${ms(r.off.p95)} 升到 ${ms(r.peak.p95)}（+${ms(tail.ms)}，尾部延迟变差${lat ? "" : "，P50 基本不变"}）`)
      if (fail) parts.push(`失败率从 ${pct(r.off.fail_rate, 2)} 升到 ${pct(r.peak.fail_rate, 2)}`)
      reasons.push(`观察到高峰时段劣化：${parts.join("，")}。这是观测结果，不能据此认定运营商拥塞或线路问题。`)
    }
  }
  // With a peak-hour rise already found, the all-day spread mostly measures
  // that rise; variability is then judged outside the peak.
  const within = flags.includes("peak") && enough(r.off, c, c.min_period_samples) ? r.off : s
  const spikeShare = within.spikes && within.answered > 0 ? (within.spikes / within.answered) * 100 : 0
  if (sufficient && spikeShare >= c.spike_share && (within.spikes ?? 0) >= c.fail_min && !flags.includes("volatile")) {
    flags.push("volatile")
    reasons.push(`间歇性尖峰：${within === s ? "" : "非高峰时段"}${pct(spikeShare, 1)} 的连接（${within.spikes} 次）比 P50 慢 ${c.spike_ms} ms 以上且至少一倍，最大 ${ms(within.max)}。少于 5% 时 P95 看不出来。`)
  }
  if (sufficient && !flags.includes("volatile")) {
    if (within.p50_exact && within.spread !== null && within.p50 !== null) {
      if (within.spread >= c.spread_ms && within.spread >= (within.p50 * c.spread_ratio) / 100) {
        flags.push("volatile")
        reasons.push(`${within === s ? "" : "非高峰时段"}P95 比 P50 高 ${ms(within.spread)}（P50 ${ms(within.p50)}，P95 ${ms(within.p95)}）：时常出现明显更慢的连接。这是单次连接延迟的离散程度，不是精确的抖动测量。`)
      }
    } else if (within.hourly_p95 !== null && within.p50 !== null) {
      const d = within.hourly_p95 - within.p50
      if (d >= c.spread_ms && d >= (within.p50 * c.spread_ratio) / 100) {
        flags.push("volatile")
        reasons.push(`各小时中位数之间相差较大（小时中位数 P95 比 P50 高 ${ms(d)}）：典型延迟随时间明显变化。小时汇总无法给出单次连接的 P95。`)
      }
    }
  }
  // This window against the previous one, at one resolution.
  if (period === "all" && r.cmp_available && enough(r.recent, c, c.min_period_samples) && enough(r.previous, c, c.min_period_samples)) {
    const lat = worse(r.recent.p50, r.previous.p50, c)
    const tailNow = r.recent.p95 ?? r.recent.hourly_p95
    const tailBefore = r.previous.p95 ?? r.previous.hourly_p95
    const tail = worse(tailNow, tailBefore, c)
    const fail = r.recent.fail_rate !== null && r.previous.fail_rate !== null && r.recent.fail_rate - r.previous.fail_rate >= c.degrade_fail_pp && r.recent.failed >= c.fail_min
    if (lat || tail || fail) {
      flags.push("decline")
      const parts = []
      if (lat) parts.push(`P50 从 ${ms(r.previous.p50)} 升到 ${ms(r.recent.p50)}`)
      if (tail) parts.push(`${r.recent.p95 !== null ? "P95" : "小时中位数 P95"} 从 ${ms(tailBefore)} 升到 ${ms(tailNow)}`)
      if (fail) parts.push(`失败率从 ${pct(r.previous.fail_rate, 2)} 升到 ${pct(r.recent.fail_rate, 2)}`)
      reasons.push(`与前一个同长度时段相比质量下降：${parts.join("，")}。仅为统计变化，不能据此推断线路变更、商家故障或攻击。${r.series_since === null ? "本版本之前目标、间隔或节点分配是否变过无法确认，两期不一定完全可比。" : ""}`)
    }
  }
  // Rounds missing while the node was online -- a resolver overrunning 900 ms
  // among them -- are neither failures nor successes; too many and "stable"
  // would rest on the rounds that happened to work.
  const missingOnline = expectedOnline !== null && expectedOnline > 0 ? Math.max(0, 100 - (s.attempts / expectedOnline) * 100) : 0
  if (sufficient && flags.length === 0) {
    if (missingOnline >= 10) {
      flags.push("limited")
      reasons.push(`没有发现失败或劣化，但节点在线期间约 ${pct(missingOnline, 0)} 的轮次没有结果（如解析超时），不能判定为稳定。`)
    } else if (s.p50_exact) {
      flags.push("stable")
      reasons.push(`表现稳定：P50 ${ms(s.p50)}，P95 ${ms(s.p95)}，失败率 ${pct(s.fail_rate, 2)}。`)
    } else {
      flags.push("limited")
      reasons.push("小时汇总下未见明显异常；没有单次连接的 P95，证据有限。")
    }
  }
  if (r.approximate) reasons.push("时区不是整点偏移，小时汇总按起始时刻归入本地小时，高峰划分为近似。")
  return { flags, reasons, sufficient }
}

/**
 * Nodes showing the same degradation to the same target on the same local
 * dates. Observation only: several nodes flagged in one window is not enough,
 * the days must coincide -- at least `shared_min_nodes` nodes degraded on each
 * of at least two common dates (one for a 24-hour range).
 */
export function shared(
  rows: { node: Pick<Node, "id" | "name">; a: NetAssessment; r: Pick<NodeResult, "peak_days" | "decline_days"> }[],
  c: NetConfig,
  days: number,
) {
  const need = days <= 1 ? 1 : 2
  const of = (flag: Flag, key: "peak_days" | "decline_days") => {
    const flagged = rows.filter((x) => x.a.flags.includes(flag))
    const count = new Map<string, string[]>()
    for (const x of flagged) for (const d of x.r[key] ?? []) count.set(d, [...(count.get(d) ?? []), x.node.name])
    const dates = [...count].filter(([, names]) => names.length >= c.shared_min_nodes).map(([d]) => d).sort()
    if (dates.length < need) return { nodes: [] as string[], dates: [] as string[] }
    const nodes = [...new Set(dates.flatMap((d) => count.get(d)!))]
    return { nodes, dates }
  }
  return { peak: of("peak", "peak_days"), decline: of("decline", "decline_days") }
}

export type Change2 = { p50: number | null; p95: number | null; fail: number | null }
/** Differences between two slices, for the comparison table. */
export function delta(now: NetStats, before: NetStats): Change2 {
  const d = (a: number | null, b: number | null) => (a === null || b === null ? null : a - b)
  return { p50: d(now.p50, before.p50), p95: d(now.p95 ?? now.hourly_p95, before.p95 ?? before.hourly_p95), fail: d(now.fail_rate, before.fail_rate) }
}
