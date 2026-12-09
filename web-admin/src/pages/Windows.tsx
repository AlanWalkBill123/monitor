// Enhanced fork: the Windows agent's notes in the install dialog, and the note
// on how this hub itself is upgraded. The edition tabs are in Editions.tsx.
import { Badge } from "@/components/ui/badge"

export type WindowsBundle = { version: string; source: string } | null | undefined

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
      {/* Enhanced fork (Phase 11.1). */}
      <p>
        暴露面采集：新安装时开启（只读本机监听的端口，不扫描）；已安装的机器重装或更新时保持原设置。在机器上关闭：monitor-agent.exe install --exposure off
      </p>
    </div>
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
