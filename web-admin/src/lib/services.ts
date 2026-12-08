// Enhanced fork (Phase 11): what is known about a service's software, and how
// it is known. Entered by hand on the 资产 page and stored beside the asset
// record (src/assets.rs, `asset:svc:<id>`). Nothing here is collected.

export type ServiceMeta = {
  software: string
  install: string
  version: string
  version_source: string
  verified_at: number
  image: string
  digest: string
  access: string
  reference: string
  importance: string
}

export const EMPTY_META: ServiceMeta = {
  software: "", install: "", version: "", version_source: "", verified_at: 0,
  image: "", digest: "", access: "", reference: "", importance: "",
}

export const INSTALLS: [string, string][] = [["", "未填"], ["package", "系统软件包"], ["docker", "Docker 镜像"], ["binary", "二进制文件"], ["script", "安装脚本"], ["other", "其他"]]
export const VERSION_SOURCES: [string, string][] = [["", "未填"], ["installed_package", "已安装包版本"], ["running_verified", "已核实运行版本"], ["manual", "手动声明"], ["unknown", "未知"]]
export const ACCESS: [string, string][] = [["", "未填"], ["public", "直接公网访问"], ["reverse_proxy", "经反向代理"], ["overlay", "仅组网（如 NetBird）"], ["private", "仅内网"], ["loopback", "仅本机"], ["none", "不对外"], ["other", "其他"]]
export const IMPORTANCE: [string, string][] = [["", "未填"], ["critical", "关键"], ["high", "高"], ["normal", "一般"], ["low", "低"]]

/** A version older than this is shown as stale. */
export const STALE_DAYS = 90

export const isEmptyMeta = (m: ServiceMeta) => JSON.stringify({ ...EMPTY_META, ...m }) === JSON.stringify(EMPTY_META)

/**
 * The version as it may be relied on: whose word it is, and whether it is
 * still current. An installed package is what is on disk, not necessarily
 * what runs; a tag names whatever was pulled; a digest identifies an image
 * but says nothing of the application's version.
 */
export function versionStatus(m: ServiceMeta, now: number): { label: string; tone: string; notes: string[] } {
  const notes: string[] = []
  const tag = m.image.includes(":") ? m.image.slice(m.image.lastIndexOf(":") + 1) : m.image ? "latest" : ""
  if (tag && /^(latest|stable|main|master)$/i.test(tag)) notes.push(`镜像标签 ${tag} 不是版本号，只代表拉取时的那个镜像`)
  if (m.digest) notes.push("摘要只标识镜像本身，不代表应用的语义版本")
  if (m.version_source === "installed_package") notes.push("已安装包版本是磁盘上的版本，服务若未重启可能仍在运行旧版本")
  if (!m.version || m.version_source === "unknown") return { label: "版本未知", tone: "text-muted-foreground", notes }
  const age = m.verified_at ? Math.floor((now - m.verified_at) / 86_400) : null
  const stale = age === null || age > STALE_DAYS
  const label = m.version_source === "running_verified" ? "已核实运行版本"
    : m.version_source === "installed_package" ? "已安装包版本"
      : "手动声明"
  if (stale) {
    notes.push(age === null ? "未记录核实时间" : `${age} 天前核实，已超过 ${STALE_DAYS} 天`)
    return { label: `${label} · 待复核`, tone: "text-near", notes }
  }
  return { label: `${label} · ${age} 天前核实`, tone: "text-muted-foreground", notes }
}

/** The map the hub stores, from the rows as edited: by name, empty ones left out. */
export function metaByName(services: { name: string }[], meta: ServiceMeta[]): Record<string, ServiceMeta> {
  const out: Record<string, ServiceMeta> = {}
  services.forEach((s, i) => {
    const m = meta[i]
    if (s.name.trim() && m && !isEmptyMeta(m)) out[s.name.trim()] = m
  })
  return out
}
