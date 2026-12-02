// Enhanced fork: the Windows agent in the panel: the platform choice in the
// install dialog, the Windows card on the update page, and the note on how
// this hub itself is upgraded.
import { Copy } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"

import { Command, copy, Segments } from "@/components/common"
import type { Node } from "@/lib/api"
import { isWindows, outdatedWindows, windowsUpgradeCommand } from "@/lib/windows"

export type Platform = "linux" | "windows"
export type WindowsBundle = { version: string; source: string } | null | undefined

export const platformOf = (node: Pick<Node, "os">): Platform => (isWindows(node) ? "windows" : "linux")

export function PlatformPicker({ value, onPick }: { value: Platform; onPick: (p: Platform) => void }) {
  return (
    <Segments
      label="系统"
      value={value}
      onPick={onPick}
      options={[
        { key: "linux", label: "Linux" },
        { key: "windows", label: "Windows" },
      ]}
    />
  )
}

function TestBuild({ bundle }: { bundle: WindowsBundle }) {
  return bundle?.source === "test" ? <Badge variant="outline" className="text-near">测试构建</Badge> : null
}

/** What the install dialog shows in place of the Linux options when Windows is picked. */
export function WindowsInstallNotes({ bundle }: { bundle: WindowsBundle }) {
  if (bundle === null) {
    return <p className="text-sm text-muted-foreground">这个 hub 没有内置 Windows agent，无法生成 Windows 安装命令。</p>
  }
  return (
    <div className="space-y-1.5 text-xs leading-relaxed text-muted-foreground">
      <p className="flex flex-wrap items-center gap-2">
        <span>
          Windows agent {bundle ? <span className="font-medium text-foreground">v{bundle.version}</span> : "…"}，由本 hub 提供并校验 SHA-256
        </span>
        <TestBuild bundle={bundle} />
      </p>
      <p>在「以管理员身份运行」的 PowerShell 中粘贴执行。支持 Windows 10 / Windows Server 2016 及以上的 64 位系统，不修改执行策略。</p>
      <p>安装为 Windows 服务（LocalService 账户），开机自启。默认只统计物理网卡的流量；要指定网卡，在该机器上运行 monitor-agent.exe install --iface 网卡名。</p>
    </div>
  )
}

/** The Windows card of the update page: Windows nodes against the bundled agent, never the Linux release. */
export function WindowsUpdateCard({ nodes, site, refusal, bundle }: {
  nodes: Node[]
  site: string
  refusal: string
  bundle: WindowsBundle
}) {
  const windows = nodes.filter(isWindows)
  if (!bundle && windows.length === 0) return null
  const outdated = bundle ? outdatedWindows(nodes, bundle.version) : []
  const upgrade = refusal ? "" : windowsUpgradeCommand(site)
  return (
    <Card className="gap-4 p-5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="flex items-center gap-2 text-sm font-medium">
          Windows agent <TestBuild bundle={bundle} />
        </h3>
        <span className="text-xs text-muted-foreground">
          {!bundle
            ? "这个 hub 没有内置 Windows agent"
            : outdated.length
              ? <>内置 v{bundle.version} · <span className="font-medium text-foreground">{outdated.length} 台待升级</span></>
              : windows.length
                ? `全部已是 v${bundle.version}`
                : `内置 v${bundle.version}，暂无 Windows 节点`}
        </span>
      </div>
      {bundle && outdated.length > 0 && (
        <>
          <p className="text-xs leading-relaxed text-muted-foreground">
            在每台 Windows 机器的管理员 PowerShell 中执行一次。不含凭证，保留机器上已有的配置。待升级：
            {outdated.map((n) => `${n.name}（v${n.agent_version}）`).join("、")}
          </p>
          {upgrade && (
            <>
              <Command>{upgrade}</Command>
              <div>
                <Button size="sm" variant="secondary" onClick={() => copy(upgrade)}>
                  <Copy className="size-4" /> 复制命令
                </Button>
              </div>
            </>
          )}
        </>
      )}
    </Card>
  )
}

/** Under the hub card: an official image would silently drop this build's features. */
export function EnhancedHubNote() {
  return (
    <p className="text-xs leading-relaxed text-muted-foreground">
      这是增强版 hub（总览、续费管理、Windows agent）。升级时请换用对应的增强版镜像 ghcr.io/alanwalkbill123/monitor:v版本-custom.N；
      换回官方镜像会失去这些功能，并恢复在线节点自动顺延到期时间。
    </p>
  )
}
