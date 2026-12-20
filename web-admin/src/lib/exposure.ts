// Enhanced fork (Phase 11): 暴露面监控's wording and small derivations, kept
// apart from the page so they can be tested. What the hub stores and why:
// custom/EXPOSURE.md.
import { isWindows } from "./windows.ts"

export type Delivery = { id: string; channel: string; ok: boolean; definite: boolean; attempts: number; error: string; at: number; retry_at: number | null; retry: { at: number; ok: boolean; definite: boolean; error: string } | null }
export type Change = {
  at: number; node: number; kind: string; key: string; proto: string; addr: string; port: number; class: string
  eph: boolean; expected: boolean; required: boolean; before: string[]; detail: string; seq: number; first: number; seen: number
  delivery: string; deliveries: Delivery[]
}
export type HistoryRow = { key: string; change: Change; text: string }
export type Counts = {
  current: number; unexpected: number; pending: number; missing: number; baseline: number; missing_required: number
  // Exposure UX v2: `attention` = `unexpected` + `unexpected_ephemeral` (ephemeral-range UDP that stayed).
  attention?: number; unexpected_ephemeral?: number
}
/** The hub's port-based suggestion (src/exposure/ident.rs): never an observed process. */
export type Hint = { name: string; group: string; certainty: "suggested" | "candidate"; basis: string }
export type NodeRow = {
  id: number; name: string; group?: string; os: string; agent_version: string; online: boolean; known: boolean
  edition: string; supported: boolean; enabled: boolean; state: string; at: number; received: number
  status: string; reason: string; reviewed: boolean; initialized: boolean; counts: Counts
}
export type Config = {
  enabled: boolean; new_tcp: boolean; new_udp: boolean; broadened: boolean; gone: boolean; required_gone: boolean
  cooldown_hours: number; retention_days: number; channels: string[]
}
export type Overview = { nodes: NodeRow[]; config: Config; view?: import("./exposureGroups.ts").ViewPrefs; now: number; stale_after: number }
export type EndpointRow = {
  key: string; proto: string; addr: string; port: number; sockets: number; eph: boolean; class: string
  expected: boolean; required: boolean; confirmed: boolean; streak: number; need: number
  family: string; service: Hint | null
}
export type BaselineRow = {
  key: string; proto: string; addr: string; port: number; class: string; note: string; required: boolean
  since: number; by: string; present: boolean; confirmed: boolean; missing: number
  family: string; service: Hint | null
}
export type Detail = {
  node: { id: number; name: string; os: string; kernel: string; agent_version: string; online: boolean }
  state: string
  collector: {
    edition: string; supported: boolean; enabled: boolean; run: string; seq: number; at: number; received: number
    status: string; reason: string; scope: string; check: string; sources: [string, string][]; truncated: boolean
    rows: number; cost_us: number; eph: [number, number]; collections: number; initialized: boolean
  }
  reviewed: boolean; rev: string; counts: Counts; endpoints: EndpointRow[]; baseline: BaselineRow[]
  pending_gone: Record<string, number>; history: HistoryRow[]; now: number; stale_after: number
}

export type Member = { key: string; at: number; kind: string; endpoint: string; delivery: string; text: string }
/** One entry of `GET /api/exposure/{id}/timeline` (src/exposure/timeline.rs). */
export type TimelineEntry =
  | { type: "event"; key: string; change: Change; text: string }
  | {
    type: "churn"; endpoint: string; proto: string; addr: string; port: number; class: string; expected: boolean
    first: number; last: number; count: number; appeared: number; disappeared: number; deliveries: Record<string, number>; members: Member[]
  }
  | { type: "batch"; kind: string; at: number; count: number; members: Member[] }
export type Timeline = { entries: TimelineEntry[]; read: number; next_cursor: string | null }

/** Each state with its label, its tone, and whether what is shown can be relied on as current. */
export const STATE: Record<string, { label: string; tone: string; hint: string }> = {
  ok: { label: "正常", tone: "text-emerald-600 dark:text-emerald-400 border-emerald-600/40", hint: "最近一次采集完整" },
  partial: { label: "不完整", tone: "text-near border-near/40", hint: "采集被截断或有无法解析的行：列出的确实存在，未列出的不能当作已关闭" },
  denied: { label: "无权读取", tone: "text-destructive border-destructive/40", hint: "节点拒绝读取监听表；不提升权限，结果视为未知" },
  collector_unsupported: { label: "无法采集", tone: "text-destructive border-destructive/40", hint: "节点隐藏了监听表（如 ProcSubset=pid）；结果未知，不是「没有端口」" },
  failed: { label: "采集失败", tone: "text-destructive border-destructive/40", hint: "读取出错；结果未知" },
  scope_unknown: { label: "范围不明", tone: "text-near border-near/40", hint: "读到的表里找不到 agent 自己的连接，可能不是本机的网络命名空间；不据此判断端口消失" },
  stale: { label: "已过期", tone: "text-near border-near/40", hint: "超过 50 分钟没有新的采集；显示的是最后一次结果" },
  offline: { label: "离线", tone: "text-muted-foreground", hint: "节点离线；保留最后一次结果，不视为端口关闭" },
  waiting: { label: "等待首次采集", tone: "text-muted-foreground", hint: "已开启，尚未收到采集结果" },
  disabled: { label: "未开启", tone: "text-muted-foreground", hint: "agent 支持但节点管理员未开启；需在节点本机开启，面板无法远程开启" },
  unsupported: { label: "不支持", tone: "text-muted-foreground", hint: "此 agent 没有采集功能（官方 agent 或旧版本）；不是「没有端口」" },
}

export const stateOf = (s: string) => STATE[s] ?? { label: s, tone: "", hint: "" }

/** Whether the counts describe a current, complete view. */
export const reliable = (s: string) => s === "ok"

export const CLASS: Record<string, string> = {
  wildcard: "所有地址",
  loopback: "仅本机",
  link_local: "链路本地",
  private: "内网",
  overlay: "组网（100.64/10）",
  public: "公网地址",
  other: "其他",
}

export const KIND: Record<string, string> = {
  initial: "初始基线",
  new: "新监听",
  returned: "基线内重新出现",
  new_loopback: "新的仅本机监听",
  broadened: "绑定范围扩大",
  rebound: "绑定地址变化",
  gone: "消失",
  scope_changed: "命名空间变化",
  enabled: "开启采集",
  disabled: "关闭采集",
  accepted: "接受为预期",
  removed: "移出基线",
  required: "标为必需",
  not_required: "取消必需",
}

export const DELIVERY: Record<string, [string, string]> = {
  pending: ["待发送", "text-near border-near/40"],
  record: ["仅记录", "text-muted-foreground"],
  off: ["通知已关闭", "text-muted-foreground"],
  suppressed: ["冷却中", "text-muted-foreground"],
  sent: ["已通知", "text-emerald-600 dark:text-emerald-400 border-emerald-600/40"],
  partial: ["部分送达", "text-near border-near/40"],
  failed: ["发送失败", "text-destructive border-destructive/40"],
  uncertain: ["结果不确定", "text-near border-near/40"],
  retrying: ["等待重试", "text-near border-near/40"],
  no_channel: ["未选渠道", "text-near border-near/40"],
}

export const proto = (p: string) => (p === "t" ? "TCP" : "UDP")
export const address = (a: string) => (a.includes(":") ? `[${a}]` : a)
export const endpoint = (e: { proto: string; addr: string; port: number }) => `${proto(e.proto)} ${address(e.addr)}:${e.port}`

/** The edition a node runs, from its hello and its system. */
export function edition(n: { edition: string; os: string; agent_version: string }): string {
  if (n.edition === "custom-linux") return "定制版 Linux"
  if (n.edition === "custom-linux-test") return "定制版 Linux（测试密钥）"
  if (isWindows(n)) return "Windows"
  return n.agent_version ? "官方 Linux" : "—"
}

/**
 * A Linux node running the custom edition, told apart without the exposure
 * API by its four-part version (the official agent's is three-part). The
 * update page leaves these out: the official upgrade command would replace
 * the custom edition with the official one.
 */
export const isCustomLinux = (n: { os: string; agent_version: string }) =>
  !isWindows(n) && /^\d+\.\d+\.\d+\.\d+$/.test(n.agent_version)

/** What an observed endpoint is, as one word for the table. */
export function standing(e: EndpointRow): { label: string; tone: string } {
  if (e.expected) return { label: e.required ? "基线·必需" : "基线内", tone: "text-muted-foreground" }
  if (!e.confirmed) {
    return e.eph
      ? { label: `临时 UDP（${e.streak}/${e.need}）`, tone: "text-muted-foreground" }
      : { label: `待确认（${e.streak}/${e.need}）`, tone: "text-near" }
  }
  if (e.class === "loopback") return { label: "非基线·仅本机", tone: "text-muted-foreground" }
  return { label: "非基线", tone: "text-destructive" }
}

/** A baseline entry's presence, never reading unknown as gone. */
export function presence(b: BaselineRow, state: string): { label: string; tone: string } {
  if (b.present) return { label: "在监听", tone: "text-muted-foreground" }
  if (!reliable(state)) return { label: "未知（采集不完整或不可用）", tone: "text-muted-foreground" }
  if (b.missing > 0) return { label: `待确认消失（${b.missing}/2）`, tone: "text-near" }
  return { label: b.required ? "未监听（必需）" : "未监听", tone: b.required ? "text-destructive" : "text-near" }
}
