import { Activity, ArrowUpCircle, Bell, ClipboardCheck, Database, Gauge, LayoutDashboard, Palette, Plug, Radar, Radio, Server, Settings, Shield, Wallet } from "lucide-react"
import { useEffect, useRef } from "react"

import { behind, type Node, outdatedAgents } from "@/lib/api"
import { isCustomLinux } from "@/lib/exposure"
import { linuxNodes, outdatedWindows } from "@/lib/windows"
import { Analysis } from "@/pages/Analysis"
import { Assets } from "@/pages/Assets"
import { Exposure } from "@/pages/Exposure"
import { Inspect } from "@/pages/Inspect"
import { Integrations } from "@/pages/Integrations"
import { Network } from "@/pages/Network"
import { Dashboard } from "@/pages/Dashboard"
import { Data } from "@/pages/Data"
import { Nodes } from "@/pages/Nodes"
import { Notify } from "@/pages/Notify"
import { Ping } from "@/pages/Ping"
import { Security } from "@/pages/Security"
import { SettingsTab } from "@/pages/Settings"
import { Themes } from "@/pages/Themes"
import { Update, useVersions } from "@/pages/Update"

// Each area is its own route rather than a tab, so a page can be linked to and a
// reload returns to the same section.
const ADMIN_SECTIONS = [
  // Enhanced fork: the overview, and the page /admin opens on.
  { path: "/admin/overview", label: "总览", icon: LayoutDashboard },
  { path: "/admin/nodes", label: "节点", icon: Server },
  // Enhanced fork: cost, recovery, purpose and renewal intention.
  { path: "/admin/assets", label: "资产管理", icon: Wallet },
  // Enhanced fork: what the stored history says about each node's use.
  { path: "/admin/analysis", label: "资源分析", icon: Gauge },
  // Enhanced fork: what the stored probe results say about each node's network.
  { path: "/admin/network", label: "网络分析", icon: Activity },
  // Enhanced fork: scheduled reports and sustained-anomaly alerts.
  { path: "/admin/inspect", label: "巡检报告", icon: ClipboardCheck },
  // Enhanced fork (Phase 11): locally observed listening ports against a baseline.
  { path: "/admin/exposure", label: "暴露面监控", icon: Radar },
  // Enhanced fork (Phase 12): credentials for AI assistants, read-only.
  { path: "/admin/integrations", label: "外部接入", icon: Plug },
  { path: "/admin/ping", label: "延迟", icon: Radio },
  { path: "/admin/notify", label: "通知", icon: Bell },
  { path: "/admin/data", label: "数据", icon: Database },
  { path: "/admin/themes", label: "主题", icon: Palette },
  { path: "/admin/security", label: "安全", icon: Shield },
  { path: "/admin/settings", label: "设置", icon: Settings },
  { path: "/admin/update", label: "更新", icon: ArrowUpCircle },
] as const

export function Admin({
  path,
  go,
  nodes,
  refresh,
  site,
  refusal,
  reloadMe,
}: {
  path: string
  go: (to: string) => void
  nodes: Node[]
  refresh: () => void
  site: string
  refusal: string
  reloadMe: () => void
}) {
  const { versions, reload } = useVersions()
  // Below `md` the sections are one scrolling row about twice the width of a
  // phone, so a page opened directly would otherwise have its button out of
  // view. Only the row scrolls, never the window.
  const navRef = useRef<HTMLElement>(null)
  useEffect(() => {
    const nav = navRef.current
    const current = nav?.querySelector<HTMLElement>("[aria-current=page]")
    if (!nav || !current) return
    const row = nav.getBoundingClientRect()
    const button = current.getBoundingClientRect()
    if (button.left < row.left || button.right > row.right) {
      nav.scrollLeft += button.left - row.left - (row.width - button.width) / 2
    }
  }, [path])
  // One dot for both; the page separates them. Absent when switched off on that
  // page, or when the lookup failed and the page has nothing to say.
  const updates =
    !!versions?.notice
    && (behind(versions.hub, versions.hub_latest)
      || outdatedAgents(linuxNodes(nodes).filter((n) => !isCustomLinux(n)), versions.agent_latest).length > 0
      || (!!versions.windows_agent && outdatedWindows(nodes, versions.windows_agent.version).length > 0))
  return (
    <div className="flex flex-col gap-6 md:flex-row">
      <nav ref={navRef} className="flex gap-1 overflow-x-auto md:w-44 md:shrink-0 md:flex-col md:overflow-visible">
        {ADMIN_SECTIONS.map(({ path: to, label, icon: Icon }) => {
          const active = path === to
          return (
            <button
              key={to}
              onClick={() => go(to)}
              aria-current={active ? "page" : undefined}
              className={`flex shrink-0 items-center gap-2 rounded-md px-3 py-2 text-sm transition-colors ${
                active ? "bg-secondary font-medium" : "text-muted-foreground hover:bg-muted hover:text-foreground"
              }`}
            >
              <Icon className="size-4" />
              {label}
              {to === "/admin/update" && updates && (
                <span className="ml-1 size-1.5 shrink-0 rounded-full bg-foreground md:ml-auto" title="有新版本" />
              )}
            </button>
          )
        })}
      </nav>

      <div className="min-w-0 flex-1">
        {path === "/admin/overview" ? (
          <Dashboard nodes={nodes} refresh={refresh} go={go} />
        ) : path === "/admin/assets" ? (
          <Assets nodes={nodes} refresh={refresh} />
        ) : path === "/admin/analysis" ? (
          <Analysis nodes={nodes} />
        ) : path === "/admin/network" ? (
          <Network nodes={nodes} />
        ) : path === "/admin/inspect" ? (
          <Inspect />
        ) : path === "/admin/exposure" ? (
          <Exposure />
        ) : path === "/admin/integrations" ? (
          <Integrations />
        ) : path === "/admin/ping" ? (
          <Ping nodes={nodes} />
        ) : path === "/admin/notify" ? (
          <Notify nodes={nodes} refresh={refresh} />
        ) : path === "/admin/data" ? (
          <Data />
        ) : path === "/admin/themes" ? (
          <Themes />
        ) : path === "/admin/security" ? (
          <Security site={site} />
        ) : path === "/admin/settings" ? (
          <SettingsTab onSaved={reloadMe} />
        ) : path === "/admin/update" ? (
          <Update versions={versions} reload={reload} nodes={nodes} site={site} refusal={refusal} />
        ) : (
          <Nodes nodes={nodes} refresh={refresh} site={site} refusal={refusal} />
        )}
      </div>
    </div>
  )
}
