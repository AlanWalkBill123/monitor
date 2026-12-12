// Enhanced fork (Phase 12, custom.13): 外部接入. Wording and derivations for the page
// (pages/Integrations.tsx); the hub decides everything (src/ai/), this only
// describes it.

export type NodeSel = { mode: "" | "all" | "ids" | "groups"; ids: number[]; groups: string[] }

export type CredStats = { requests: number; refused: number; bytes: number; last_at: number; last_ip: string; last_op: string }

export type Credential = {
  id: string
  name: string
  assistant: string
  protocols: string[]
  nodes: NodeSel
  scopes: string[]
  /** Issued before custom.13 and not yet confirmed for the network-neutral model. */
  needs_confirmation: boolean
  confirmed_at: number
  /** custom.12's stored reach, shown only while confirmation is pending. */
  legacy_reach: string[] | null
  created_at: number
  expires_at: number
  revoked_at: number
  void_at: number
  void_reason: string
  status: "active" | "revoked" | "expired" | "void"
  shown: string
  rate: number
  old_until: number | null
  rotated_at: number
  stats: CredStats | null
}

export type Config = {
  enabled: boolean
  allowed_hosts: string[]
  base_url: string
  global_per_min: number
  history_per_min: number
  audit_days: number
  notify: { dead_token: boolean; lockout: boolean; switch: boolean }
  /** Legacy (custom.12), never edited here; sent back as it came. */
  public_peers: string[]
}

export type Status = {
  config: Config
  defaults: Config
  enabled: boolean
  listener: { configured: string; bound: boolean; error: string; since: number; allow_peers: string[]; wildcard: boolean }
  /** none: every peer that reaches the port may try to authenticate. */
  source_restriction: "none" | "ranges"
  /** Unconfirmed credentials from before custom.13 are refused on this listener. */
  legacy_blocked: boolean
  refused_peers: number
  connections: { open: number; max: number; per_peer: number; refused_full: number }
  state_problem: string
  credentials: Credential[]
  today: { served: number; refused: number; rate_limited: number }
  nodes: { id: number; name: string; group: string }[]
  scopes: string[]
  default_scopes: string[]
  assistants: string[]
  max_days: number
  tools: string[]
  now: number
}

export type AuditEvent = {
  at: number
  cred: string
  name: string
  proto: string
  op: string
  args: string
  nodes: number
  status: number
  reason: string
  bytes: number
  ms: number
  ip: string
  count: number
}

export const ASSISTANT: Record<string, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
  grok_cli: "Grok CLI",
  grok_bot: "Grok Bot",
  xai_api: "xAI API",
  chatgpt: "ChatGPT",
  muse: "Meta Muse",
  grok_app: "Grok 应用",
  script: "脚本 / REST",
  other: "其他",
}

/**
 * Assistants that run in their vendor's cloud: they connect from the vendor's
 * servers, so they need an address those can reach (in practice a public
 * HTTPS name through a reverse proxy). ChatGPT-type apps also need OAuth,
 * which is not offered yet.
 */
export const OAUTH_ONLY = new Set(["chatgpt", "muse", "grok_app"])
export const CLOUD = new Set(["grok_bot", "xai_api", "chatgpt", "muse", "grok_app"])

export const SCOPE: Record<string, { label: string; sensitive?: boolean; hint: string }> = {
  "monitor.status": { label: "状态与版本", hint: "节点在线状态、系统、当前负载、agent 版本" },
  "monitor.resource": { label: "资源分析", hint: "CPU、内存、磁盘、网络统计和规则结论" },
  "monitor.network": { label: "网络分析", hint: "TCP 探测统计和指标（目标地址另需「真实 IP 地址」）" },
  "monitor.exposure": { label: "暴露面", hint: "本机监听观测、基线和变化（具体地址另需「真实 IP 地址」）" },
  "monitor.services": { label: "服务与版本", hint: "服务清单、版本、声明的访问方式" },
  "monitor.assets": { label: "资产信息", hint: "用途、重要性、续费意向、服务商" },
  "monitor.inspection": { label: "巡检与告警", hint: "未结束的告警、告警记录、实时摘要；从不提供报告原文" },
  "monitor.finance": { label: "成本与续费", sensitive: true, hint: "价格、到期日、经济性、回收项目和收款" },
  "monitor.addresses": { label: "真实 IP 地址", sensitive: true, hint: "节点 IP、监听的具体地址、探测目标地址" },
  "monitor.notes": { label: "私有备注", sensitive: true, hint: "节点备注、资产备注、服务备注、回收对象" },
}

export const STATUS: Record<Credential["status"], [string, string]> = {
  active: ["有效", "text-foreground"],
  revoked: ["已撤销", "text-muted-foreground"],
  expired: ["已过期", "text-near"],
  void: ["已作废", "text-destructive"],
}

export const VOID_REASON: Record<string, string> = {
  restore: "数据库恢复或迁移",
  manual: "管理员全部作废",
  backup: "来自备份文件",
}

export const REASON: Record<string, string> = {
  unknown_token: "无效凭据",
  revoked: "已撤销的凭据",
  expired: "已过期的凭据",
  void: "已作废的凭据",
  rotated: "已轮换的旧密钥",
  scope: "缺少数据范围",
  protocol: "协议未授权",
  legacy_network: "旧凭据待确认",
  reach: "路由未授权（旧版）",
  confirmed: "管理员确认",
  rate: "超出速率",
  busy: "繁忙",
  timeout: "超时",
  disabled: "外部接入已停用",
  lockout: "地址已暂时封禁",
  bad_request: "请求不对",
  too_large: "结果过大",
  origin: "浏览器来源被拒",
  host: "主机名不允许",
  not_found: "不存在",
  switch: "开关变更",
  error: "失败",
}

/** How the node selection reads in the table. */
export function nodeSummary(sel: NodeSel, total: number): string {
  if (sel.mode === "all") return `全部 ${total} 个（含以后新增）`
  if (sel.mode === "ids") return `${sel.ids.length} 个指定节点`
  if (sel.mode === "groups") return `分组 ${sel.groups.join("、")}`
  return "未选择"
}

/** Whole days until `at`, never negative. */
export function daysLeft(at: number, now: number): number {
  return Math.max(0, Math.ceil((at - now) / 86_400))
}

export function sensitive(scopes: string[]): string[] {
  return scopes.filter((s) => SCOPE[s]?.sensitive)
}

export type Draft = {
  name: string
  assistant: string
  protocols: string[]
  nodes: NodeSel
  scopes: string[]
  days: number
  rate: number
}

/** What stops a draft from being saved, or null. Mirrors the hub's checks. */
export function draftError(d: Draft, maxDays: number): string | null {
  if (!d.name.trim()) return "请填写名称"
  if (!d.assistant) return "请选择助手"
  if (d.protocols.length === 0) return "请至少选择 REST API 或 MCP"
  if (d.nodes.mode === "") return "请明确选择节点范围：全部、指定节点或按分组"
  if (d.nodes.mode === "ids" && d.nodes.ids.length === 0) return "请选择节点"
  if (d.nodes.mode === "groups" && d.nodes.groups.length === 0) return "请选择分组"
  if (d.scopes.length === 0) return "请至少选择一项数据范围"
  if (!(d.days >= 1 && d.days <= maxDays)) return `有效期需在 1–${maxDays} 天之间`
  if (!(d.rate >= 1 && d.rate <= 600)) return "速率需在 1–600 次/分钟之间"
  return null
}

/** The address assistants use: the configured one, else a placeholder to fill in. */
export function baseUrl(config: Config, listen: string): string {
  if (config.base_url) return config.base_url
  const port = listen.split(":").pop() || "28082"
  return `http://<Hub 地址>:${port}`
}

/** Whether `host` (no port, no brackets) is an IP literal, which the hub always accepts. */
export function isIpLiteral(host: string): boolean {
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(host)) return host.split(".").every((p) => Number(p) <= 255)
  return host.includes(":") && /^[0-9a-fA-F:.]+$/.test(host)
}

/**
 * Why the configured connection URL would be refused by the hub's Host check,
 * or null: a host name has to be listed under 允许的主机名 (a reverse proxy
 * that keeps the client's Host header sends that name).
 */
export function hostProblem(config: Config): string | null {
  if (!config.base_url) return null
  let host: string
  try {
    host = new URL(config.base_url).hostname
  } catch {
    return "连接地址不是有效的 URL"
  }
  const bare = host.replace(/^\[|\]$/g, "")
  if (isIpLiteral(bare)) return null
  const listed = config.allowed_hosts.some((h) => h.toLowerCase() === bare.toLowerCase() || h.toLowerCase().split(":")[0] === bare.toLowerCase())
  return listed ? null : `连接地址的主机名 ${bare} 不在「允许的主机名」中，请求会被拒绝（403）`
}

/**
 * Connection recipes for one assistant. The token is referenced through an
 * environment variable, never pasted into a command line or file.
 */
export function recipes(assistant: string, base: string): { title: string; text: string }[] {
  const mcp = `${base}/mcp`
  const curl = { title: "REST（curl）", text: `export MONITOR_AI_TOKEN='mai_…'\ncurl -H "Authorization: Bearer $MONITOR_AI_TOKEN" ${base}/api/ai/v1/overview` }
  switch (assistant) {
    case "claude_code":
      return [
        { title: "Claude Code", text: `claude mcp add --transport http monitor ${mcp} \\\n  --header "Authorization: Bearer \${MONITOR_AI_TOKEN}"` },
        curl,
      ]
    case "codex":
      return [
        { title: "Codex（~/.codex/config.toml）", text: `[mcp_servers.monitor]\nurl = "${mcp}"\nbearer_token_env_var = "MONITOR_AI_TOKEN"` },
        curl,
      ]
    case "grok_cli":
      return [{ title: "Grok CLI", text: `grok mcp add --transport http monitor ${mcp} \\\n  --header "Authorization: Bearer \${MONITOR_AI_TOKEN}"` }, curl]
    case "grok_bot":
    case "xai_api":
      return [
        {
          title: "xAI API 远程 MCP（Responses API 的 tools）",
          text: `{\n  "type": "mcp",\n  "server_url": "${mcp}",\n  "server_label": "monitor",\n  "authorization": "<凭据，从密钥管理读取>"\n}`,
        },
        { title: "xAI SDK（Python）", text: `mcp(server_url="${mcp}", server_label="monitor",\n    extra_headers={"Authorization": "Bearer " + os.environ["MONITOR_AI_TOKEN"]})` },
      ]
    case "script":
    case "other":
      return [curl, { title: "MCP（任何支持 Streamable HTTP 的客户端）", text: `URL: ${mcp}\nHeader: Authorization: Bearer <凭据>` }]
    default:
      return []
  }
}

export function when(ts: number | null | undefined): string {
  if (!ts) return "—"
  return new Date(ts * 1000).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit", hour12: false })
}

export function ago(ts: number | null | undefined, now: number): string {
  if (!ts) return "从未"
  const s = Math.max(0, now - ts)
  if (s < 60) return "刚刚"
  if (s < 3_600) return `${Math.floor(s / 60)} 分钟前`
  if (s < 86_400) return `${Math.floor(s / 3_600)} 小时前`
  return `${Math.floor(s / 86_400)} 天前`
}
