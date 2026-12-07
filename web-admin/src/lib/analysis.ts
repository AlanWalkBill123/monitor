// Enhanced fork: 资源分析. Turns the hub's statistics (src/analysis.rs) into
// transparent, rule-based assessments with their reasons, and puts them beside
// the costs lib/assets.ts already computes. See custom/ANALYSIS.md.
//
// Every verdict is advisory and every rule is listed in DEFAULT_CONFIG and
// `assess`. Nothing here changes a node, its purpose, its billing or its
// renewal intention.
import type { Node } from "./api.ts"
import type { Economics, Listed } from "./assets.ts"
import { UNUSED } from "./assets.ts"

export type Stats = {
  observed_minutes: number
  coverage: number
  first: number | null
  last: number | null
  cpu_avg: number | null
  cpu_p95: number | null
  cpu_peak: number | null
  mem_avg: number | null
  mem_p95: number | null
  mem_max_mean: number | null
  disk_used: number | null
  disk_growth_per_day: number | null
  rx_avg: number | null
  tx_avg: number | null
  rx_peak: number | null
  tx_peak: number | null
  rx_bytes: number | null
  tx_bytes: number | null
  capacity_changed: boolean
}

export type Window = {
  days: number
  since: number
  now: number
  resolution: "minute" | "hour"
  kept_days: number
  retention_days: number
  beyond_retention: boolean
}

export type NodeAnalysis = { stats: Stats; created_at: number | null; cpu_cores: number; mem_total: number; disk_total: number }

export type Heatmap = {
  minutes: number[][]
  cpu: (number | null)[][]
  mem: (number | null)[][]
  net: (number | null)[][]
  approximate: boolean
}

export type AnalysisConfig = {
  min_coverage: number
  low_cpu_p95: number
  low_cpu_avg: number
  low_mem_p95: number
  /** Bytes per second, received plus sent. */
  low_net_avg: number
  tight_cpu_p95: number
  tight_mem_p95: number
  tight_disk: number
  roomy_cpu_p95: number
  roomy_mem_p95: number
  exclude: number[]
}

/** The hub's defaults (`analysis::Config::default`), conservative on purpose. */
export const DEFAULT_CONFIG: AnalysisConfig = {
  min_coverage: 70,
  low_cpu_p95: 10,
  low_cpu_avg: 5,
  low_mem_p95: 40,
  low_net_avg: 10_240,
  tight_cpu_p95: 80,
  tight_mem_p95: 85,
  tight_disk: 90,
  roomy_cpu_p95: 40,
  roomy_mem_p95: 60,
  exclude: [],
}

export const RANGES = [
  { key: "24h", label: "24 小时" },
  { key: "7d", label: "7 天" },
  { key: "30d", label: "30 天" },
  { key: "90d", label: "90 天" },
] as const
export type RangeKey = (typeof RANGES)[number]["key"]

export type Utilization = "insufficient" | "tight" | "low" | "roomy" | "normal"

export const UTILIZATION: Record<Utilization, string> = {
  insufficient: "数据不足",
  tight: "资源偏紧",
  low: "低利用率候选",
  roomy: "资源余量充足",
  normal: "正常",
}

export type Tag = "important" | "standby" | "free" | "covered" | "recovering" | "drop" | "unused" | "unclassified" | "forwarding" | "excluded" | "offline"

export const TAG_LABEL: Record<Tag, string> = {
  important: "重要节点",
  standby: "备用节点",
  free: "免费节点",
  covered: "已覆盖成本",
  recovering: "已有回血",
  drop: "到期不续",
  unused: UNUSED,
  unclassified: "未分类",
  forwarding: "转发/线路",
  excluded: "不参与续费评估",
  offline: "当前离线",
}

/** Purposes whose value is traffic rather than computation. */
export const FORWARDING = ["中转机", "线路机", "落地机", "共享转发"]
export const STANDBY = "备用资源"

export type Savings = {
  /** Monthly recurring cost that renewal would no longer incur, in the base currency. */
  gross: number | null
  /** Monthly expected recovery that would be lost with it. */
  lost: number | null
  /** gross − lost. */
  net: number | null
  /** Every figure converted; otherwise a rate or a cost is missing. */
  complete: boolean
}

export type Assessment = {
  utilization: Utilization
  tags: Tag[]
  /** Proposed for a renewal review: low utilization and nothing protecting it. */
  review: boolean
  /** Why, in the order the rules applied. */
  reasons: string[]
  /** Resource pressure found, even where history is too short to judge utilization. */
  pressure: string[]
  savings: Savings | null
}

const pct = (v: number) => `${v < 10 ? v.toFixed(1) : Math.round(v)}%`

/** Bytes per second as a rate: 12.3 KB/s, 4.56 MB/s. 1024-based, like the rest of the panel. */
export function rate(bytesPerSecond: number): string {
  const units = ["B/s", "KB/s", "MB/s", "GB/s"]
  let v = bytesPerSecond
  let i = 0
  while (v >= 1024 && i < units.length - 1) {
    v /= 1024
    i++
  }
  return `${v >= 100 || i === 0 ? Math.round(v) : v.toFixed(1)} ${units[i]}`
}

export const netAvg = (s: Stats) => (s.rx_avg === null || s.tx_avg === null ? null : s.rx_avg + s.tx_avg)

/** Whether there is enough history to judge utilization. */
export function sufficient(s: Stats, c: AnalysisConfig): boolean {
  return s.observed_minutes > 0 && s.coverage * 100 >= c.min_coverage
}

/** Observed headroom: what P95 leaves of the current capacity. An estimate, not allocatable capacity. */
export function headroom(a: NodeAnalysis) {
  const s = a.stats
  return {
    cores: s.cpu_p95 !== null && a.cpu_cores > 0 ? (a.cpu_cores * (100 - s.cpu_p95)) / 100 : null,
    mem: s.mem_p95 !== null && a.mem_total > 0 && !s.capacity_changed ? a.mem_total * (1 - s.mem_p95 / 100) : null,
    disk: s.disk_used !== null && a.disk_total > 0 ? Math.max(0, a.disk_total - s.disk_used) : null,
    /** Days until the disk fills at the observed growth, when it grows. */
    diskDays: s.disk_used !== null && a.disk_total > 0 && (s.disk_growth_per_day ?? 0) > 0
      ? (a.disk_total - s.disk_used) / s.disk_growth_per_day!
      : null,
  }
}

export function assess(
  node: Pick<Node, "id" | "online" | "name">,
  a: NodeAnalysis,
  asset: Pick<Listed, "purposes" | "important" | "intent">,
  e: Economics,
  c: AnalysisConfig,
  w: Pick<Window, "since" | "days">,
): Assessment {
  const s = a.stats
  const tags: Tag[] = []
  if (asset.important) tags.push("important")
  if (asset.purposes.includes(STANDBY)) tags.push("standby")
  if (e.cost.state === "free") tags.push("free")
  if (e.status === "full" && (e.cost.monthly ?? 0) > 0) tags.push("covered")
  else if (e.lines.length > 0) tags.push("recovering")
  if (asset.intent === "drop") tags.push("drop")
  if (asset.purposes.includes(UNUSED)) tags.push("unused")
  if (asset.purposes.length === 0) tags.push("unclassified")
  if (asset.purposes.some((p) => FORWARDING.includes(p))) tags.push("forwarding")
  if (c.exclude.includes(node.id)) tags.push("excluded")
  if (!node.online) tags.push("offline")

  const reasons: string[] = []
  const pressure: string[] = []
  const room = headroom(a)
  if (s.cpu_p95 !== null && s.cpu_p95 >= c.tight_cpu_p95) pressure.push(`CPU P95 ${pct(s.cpu_p95)} ≥ ${c.tight_cpu_p95}%`)
  if (s.mem_p95 !== null && !s.capacity_changed && s.mem_p95 >= c.tight_mem_p95) pressure.push(`内存 P95 ${pct(s.mem_p95)} ≥ ${c.tight_mem_p95}%`)
  if (s.disk_used !== null && a.disk_total > 0 && (s.disk_used / a.disk_total) * 100 >= c.tight_disk) {
    pressure.push(`磁盘已用 ${pct((s.disk_used / a.disk_total) * 100)} ≥ ${c.tight_disk}%`)
  }
  if (room.diskDays !== null && room.diskDays < 30) pressure.push(`按观察到的增长，磁盘约 ${Math.max(0, Math.round(room.diskDays))} 天后写满`)

  let utilization: Utilization
  const net = netAvg(s)
  if (!sufficient(s, c)) {
    utilization = "insufficient"
    reasons.push(s.observed_minutes === 0
      ? "所选范围内没有历史数据，暂不参与低利用率判断。"
      : `历史数据不足（覆盖 ${pct(s.coverage * 100)}，低于 ${c.min_coverage}%），暂不参与低利用率判断。`)
    if (a.created_at !== null && a.created_at > w.since) reasons.push(`节点在所选 ${w.days} 天范围内才添加，观测期较短。`)
    if (!node.online) reasons.push("当前离线：离线时段没有数据，不按 0 计算。")
  } else if (pressure.length) {
    utilization = "tight"
    reasons.push(`资源偏紧：${pressure.join("；")}。`)
  } else if (
    s.cpu_p95 !== null && s.cpu_avg !== null && s.mem_p95 !== null && net !== null && !s.capacity_changed
    && s.cpu_p95 < c.low_cpu_p95 && s.cpu_avg < c.low_cpu_avg && s.mem_p95 < c.low_mem_p95 && net < c.low_net_avg
  ) {
    utilization = "low"
    reasons.push(`CPU（P95 ${pct(s.cpu_p95)}）和内存（P95 ${pct(s.mem_p95)}）长期低利用率，网络活动也低（平均 ${rate(net)}）。`)
  } else if (s.cpu_p95 !== null && s.mem_p95 !== null && !s.capacity_changed && s.cpu_p95 < c.roomy_cpu_p95 && s.mem_p95 < c.roomy_mem_p95) {
    utilization = "roomy"
    reasons.push(`资源余量充足：CPU P95 ${pct(s.cpu_p95)}，内存 P95 ${pct(s.mem_p95)}。余量是观察估计，不等于可安全分配的容量。`)
  } else {
    utilization = "normal"
    reasons.push("利用率在正常范围。")
  }
  if (utilization !== "insufficient" && s.cpu_p95 !== null && s.cpu_p95 < c.low_cpu_p95 && net !== null && net >= c.low_net_avg) {
    reasons.push(`CPU P95 较低，但网络活动较高（平均 ${rate(net)}）${tags.includes("forwarding") ? "，符合中转/线路用途" : "，可能是正常的中转或代理节点"}。`)
  }
  // A short burst disappears into hourly means; the recorded peak keeps it.
  if (utilization !== "insufficient" && utilization !== "tight" && s.cpu_peak !== null && s.cpu_p95 !== null && s.cpu_peak >= c.tight_cpu_p95 && s.cpu_peak - s.cpu_p95 >= 30) {
    reasons.push(`记录到 CPU 峰值 ${pct(s.cpu_peak)}（单次上报），远高于 P95 ${pct(s.cpu_p95)}：存在短时高负载，${w.days > 1 ? "小时" : "分钟"}均值把它平滑掉了，评估前请确认这些任务。`)
  }
  if (s.capacity_changed) reasons.push("观察期内出现过高于当前容量的读数，机器可能调整过配置，内存百分比不作判断。")
  if (utilization === "insufficient" && pressure.length) reasons.push(`但已发现资源压力：${pressure.join("；")}。`)

  // Renewal review: low utilization, and nothing that protects the node.
  let review = utilization === "low"
  if (review) {
    if (tags.includes("offline")) { review = false; reasons.push("当前离线：先确认节点状态，离线不代表闲置，暂不列入续费评估。") }
    else if (tags.includes("important")) { review = false; reasons.push("重要基础设施，仅提供资源余量参考。") }
    else if (tags.includes("standby")) { review = false; reasons.push("备用节点，可能有意闲置。") }
    else if (tags.includes("excluded")) { review = false; reasons.push("已设置为不参与续费评估。") }
    else if (tags.includes("drop")) { review = false; reasons.push("已标记到期不续，节省已计入资产管理的潜在节省，这里不重复计算。") }
    else if (tags.includes("free")) { review = false; reasons.push("免费节点，取消没有直接节省，可以考虑改作他用。") }
    else if (tags.includes("covered") || (e.net !== null && e.net <= 0)) { review = false; reasons.push("成本已由回血覆盖或有盈余，不属于财务浪费。") }
    else if (e.cost.monthly === null) { review = false; reasons.push("成本未填或周期无法识别，无法估算节省，请先补全计费信息。") }
    else {
      if (tags.includes("unclassified")) reasons.push("用途未分类，需要人工确认用途后再决定。")
      if (tags.includes("recovering")) reasons.push("存在回血收入，不续费会同时失去这部分收入。")
      reasons.push("存在持续净支出，建议评估用途。")
    }
  }
  const savings: Savings | null = review
    ? {
      gross: e.costBase,
      lost: e.lines.length ? e.recoveryBase : 0,
      net: e.costBase === null || (e.lines.length && e.recoveryBase === null) ? null : e.costBase - (e.recoveryBase ?? 0),
      complete: e.costBase !== null && (e.lines.length === 0 || e.recoveryBase !== null),
    }
    : null
  return { utilization, tags, review, reasons, pressure, savings }
}

export type AnalysisSummary = {
  total: number
  enough: number
  low: number
  tight: number
  insufficient: number
  review: number
  /** Monthly net expense of the review candidates, in the base currency, over those that convert. */
  reviewNet: number
  reviewGross: number
  reviewLost: number
  /** Candidates whose figures could not all be converted. */
  reviewIncomplete: number
}

export function summarizeAnalysis(rows: Assessment[]): AnalysisSummary {
  const out: AnalysisSummary = { total: rows.length, enough: 0, low: 0, tight: 0, insufficient: 0, review: 0, reviewNet: 0, reviewGross: 0, reviewLost: 0, reviewIncomplete: 0 }
  for (const r of rows) {
    if (r.utilization === "insufficient") out.insufficient++
    else out.enough++
    if (r.utilization === "low") out.low++
    if (r.utilization === "tight" || r.pressure.length) out.tight++
    if (r.review && r.savings) {
      out.review++
      if (r.savings.complete) {
        out.reviewNet += r.savings.net!
        out.reviewGross += r.savings.gross!
        out.reviewLost += r.savings.lost ?? 0
      } else out.reviewIncomplete++
    }
  }
  return out
}

/**
 * Minutes a heatmap cell would hold with full coverage: each weekday-hour
 * occurs about days ÷ 7 times in the window. A cell well below that is shown
 * as thin evidence.
 */
export const expectedCellMinutes = (days: number) => Math.max(60, (days / 7) * 60)
