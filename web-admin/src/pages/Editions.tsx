// Enhanced fork (Phase 11.1): the three agent editions in the panel -- the tab
// choice and the Linux 增强版 tab of the install dialog, and the three tabs of
// the update page's agent card. Everything here produces text to copy; nothing
// is sent to a node, and no node's settings change because of a choice made here.
import { useEffect, useState } from "react"
import { ChevronRight, Copy } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"

import { Command, copy, Segments } from "@/components/common"
import { api, behind, type Node } from "@/lib/api"
import {
  EDITION_LABEL, EDITIONS, type Edition, editionOf, enhancedUpgradeCommand, type Hello, isEdition, type Source, tally, type Tally,
} from "@/lib/editions"

/** `/api/version`'s `fork_agents`: the fork's own published editions. */
export type ForkAgents = {
  checked: boolean
  linux_latest: string
  linux_relay: string | null
  /** SHA-256 of the bootstrap this hub bundles (Phase 11.1.1); absent from older hubs or if it failed its check. */
  linux_bootstrap?: string | null
  /** SHA-256 of the one-command script this hub serves for its pinned release (Phase 11.1.2); absent from older hubs or without a pin. */
  linux_oneclick?: string | null
  windows_latest: string
}

const DOCS = "https://github.com/AlanWalkBill123/agent/blob/custom/custom/LINUX.md#linux-增强版引导脚本"

// The tab a new node's dialog opens on, kept in this browser alone: a choice of
// what to show, never a setting of any node.
const PREF = "monitor:install-edition"
export function preferredEdition(): Edition {
  try {
    const v = localStorage.getItem(PREF)
    if (isEdition(v)) return v
  } catch { /* private window or blocked storage: the default */ }
  return "linux"
}
export function rememberEdition(e: Edition) {
  try { localStorage.setItem(PREF, e) } catch { /* not kept; nothing depends on it */ }
}

/** Which edition each node's agent named in its last hello, from the admin-only exposure overview. Null while loading. */
export function useHellos() {
  const [hellos, setHellos] = useState<Map<number, Hello> | null>(null)
  useEffect(() => {
    let live = true
    api<{ nodes: { id: number; known: boolean; edition: string }[] }>("/exposure")
      .then((r) => live && setHellos(new Map(r.nodes.map((n) => [n.id, { known: n.known, edition: n.edition }]))))
      // Unreadable: every node reads as unknown rather than as some edition.
      .catch(() => live && setHellos(new Map()))
    return () => { live = false }
  }, [])
  return hellos
}

export function EditionPicker({ value, onPick }: { value: Edition; onPick: (e: Edition) => void }) {
  return <Segments label="版本" value={value} onPick={onPick} options={EDITIONS.map((key) => ({ key, label: EDITION_LABEL[key] }))} />
}

// ---- Linux 增强版 sources ----

export const sourceVersion = (fork: ForkAgents | undefined, s: Source) =>
  (s === "hub" ? fork?.linux_relay : fork?.linux_latest) ?? ""
export const defaultSource = (fork: ForkAgents | undefined): Source => (fork?.linux_relay ? "hub" : "github")

/**
 * Only sources that have a version to offer are offered: a command never claims one its source does not serve.
 * `pinned` (the install dialog, Phase 11.1.2): both sources download the release this hub pins, the only one
 * the one-command installation can authenticate; a newer GitHub release is reached through the update page.
 */
export function SourcePicker({ fork, value, onPick, pinned = false }: {
  fork: ForkAgents | undefined; value: Source; onPick: (s: Source) => void; pinned?: boolean
}) {
  const options: { key: Source; label: string }[] = []
  if (pinned && fork?.linux_relay) {
    options.push({ key: "hub", label: "Hub 中转" }, { key: "github", label: "GitHub" })
    const newer = fork.linux_latest && behind(fork.linux_relay, fork.linux_latest)
    return (
      <div className="space-y-1.5">
        <Segments label="下载来源" value={value} onPick={onPick} options={options} />
        <p className="text-xs leading-relaxed text-muted-foreground">
          安装版本 <span className="font-medium text-foreground">v{fork.linux_relay}</span>：这个 hub 固定的发布，两种来源下载的是同一份文件，都按 hub 固定的清单 SHA-256 核对。
          Hub 中转：节点只需连得上这个 hub（含仅 IPv6 的机器）。GitHub：节点直接从 GitHub 下载。
          {newer && <> GitHub 上已有更新的 v{fork.linux_latest}：安装后在「更新」页用「Linux 增强版」的命令升级。</>}
        </p>
      </div>
    )
  }
  if (fork?.linux_relay) options.push({ key: "hub", label: `Hub 中转 v${fork.linux_relay}` })
  if (fork?.linux_latest) options.push({ key: "github", label: `GitHub v${fork.linux_latest}` })
  if (options.length === 0) {
    return <p className="text-xs text-muted-foreground">{fork ? "这个 hub 没有中转增强版，也查不到 GitHub 上的发布。" : "正在读取版本…"}</p>
  }
  return (
    <div className="space-y-1.5">
      <Segments label="下载来源" value={value} onPick={onPick} options={options} />
      <p className="text-xs leading-relaxed text-muted-foreground">
        Hub 中转：节点只需连得上这个 hub（含仅 IPv6 的机器），版本随 hub 版本固定。GitHub：节点直接下载最新发布。两者校验同样的签名。
      </p>
    </div>
  )
}

/** What the 增强版 tab says above its options. */
export function EnhancedInstallNotes() {
  return (
    <ul className="list-disc space-y-1 pl-4 text-xs leading-relaxed text-muted-foreground">
      <li>包含 Linux agent 的全部功能，另加本机暴露面采集：只读本机监听的 TCP 端口和绑定的 UDP 端口，不扫描端口，不上报进程、用户或命令行。</li>
      <li>独立签名发布（所有者离线 Ed25519 签名），安装前在节点上校验；仍以原有的低权限服务账户 monitor-agent 和同样的沙箱运行。</li>
      <li>
        暴露面采集：新装、或从官方 agent 换成增强版时<span className="font-medium text-foreground">开启</span>；
        已是增强版的机器更新或重装时保持原设置。通知另在「暴露面监控」里设置，默认关闭。
      </li>
      <li>在装有官方 agent 的机器上执行会换成增强版：同一个节点，凭证、配置和历史不变。</li>
    </ul>
  )
}

/**
 * Under the 增强版 command: what it runs and what it trusts, and, collapsed, the
 * independent method -- the owner's own bootstrap with the line alone.
 */
export function EnhancedSteps({ line, lineVersion }: { line: string; lineVersion: string }) {
  return (
    <div className="space-y-1.5 text-xs leading-relaxed text-muted-foreground">
      <p>
        以 root 在 VPS 上粘贴执行即可，节点只需 curl（不需要 OpenSSL）。命令从这个 hub 取得安装脚本、核对它的 SHA-256 后运行。
        脚本按 hub 固定的清单 SHA-256 核对下载的发布和两个文件；机器上已有增强版时，先由已装的 agent 用它自己的公钥校验，通过前不运行任何下载的程序；
        随后由发布自带的校验程序验证 Ed25519 签名，全部通过后才运行安装器。
      </p>
      <p>
        与官方 agent 的安装命令一样，这条命令信任这个 hub：hub 本身被入侵时，它不能提供保护（发布自带的校验程序也只由 hub 固定的哈希认证）。
      </p>
      <p>
        在机器上关闭或开启采集：<code>sh /opt/monitor/custom/current/install-custom.sh --exposure off</code>（或 <code>on</code>）。
      </p>
      <details className="group pt-1">
        <summary className="flex cursor-pointer list-none items-center gap-1.5 outline-none [&::-webkit-details-marker]:hidden">
          <ChevronRight className="size-4 transition-transform group-open:rotate-90" />
          独立可信安装
        </summary>
        <div className="mt-2 space-y-2">
          <p>
            不依赖 hub 的安装：以 root 运行你自己保存的<span className="font-medium text-foreground">「Linux 增强版引导脚本」</span>，按提示粘贴下面这一行。
            这一行只是参数，不会被当作命令执行；引导脚本和其中的公钥都来自你自己，hub 提供的内容都要经过它们校验。
          </p>
          {line && <>
            <p>这一行安装下载来源上的 v{lineVersion}。</p>
            <CopyCommand command={line} label="复制参数" />
          </>}
          <p>
            引导脚本不由面板提供：第一次使用时从 agent 仓库取得，核对其中两个公钥指纹与你自己的密钥记录一致后保存（例如存为 Termius 片段），以后每台机器都用它。
            引导脚本需要 OpenSSL 3；没有 OpenSSL 3 的系统（如 Ubuntu 20.04）可在另一台机器上核验发布清单后，用安装器的 <code>--manifest-sha256</code> 安装。
            <a className="ml-1 underline underline-offset-2 hover:text-foreground" href={DOCS} target="_blank" rel="noreferrer">说明</a>
          </p>
        </div>
      </details>
    </div>
  )
}

/** What the Linux tab adds: the same command replaces Linux 增强版. */
export function LinuxInstallNote() {
  return (
    <p className="text-xs leading-relaxed text-muted-foreground">
      在运行 Linux 增强版的机器上执行会换回官方 agent：同一个节点，暴露面采集随之停止，已有的记录和基线保留，不会被当作端口消失。
    </p>
  )
}

// ---- the update page ----

export function TallyLine({ t, target, what }: { t: Tally<Node>; target: string; what: string }) {
  const all = t.current.length + t.outdated.length + t.ahead.length + t.unknown.length
  if (!target) return <span className="text-xs text-muted-foreground">查不到版本{all ? ` · ${all} 台` : ""}</span>
  if (all === 0) return <span className="text-xs text-muted-foreground">{what} v{target} · 暂无节点</span>
  return (
    <span className="text-xs text-muted-foreground">
      {what} v{target} · {all} 台：{t.current.length} 台已是最新
      {t.outdated.length > 0 && <> · <span className="font-medium text-foreground">{t.outdated.length} 台待升级</span></>}
      {t.ahead.length > 0 && <> · {t.ahead.length} 台高于此版本</>}
      {t.unknown.length > 0 && <> · {t.unknown.length} 台版本未知</>}
      {t.offline > 0 && <> · 其中 {t.offline} 台离线</>}
    </span>
  )
}

/** Outdated nodes grouped by the version they run, collapsed, as the Linux card lists them. */
export function NodesByVersion({ nodes, title }: { nodes: Node[]; title: string }) {
  if (nodes.length === 0) return null
  const groups = new Map<string, Node[]>()
  for (const n of nodes) groups.set(n.agent_version || "未知", [...(groups.get(n.agent_version || "未知") ?? []), n])
  return (
    <details className="group border-t pt-3">
      <summary className="flex cursor-pointer list-none items-center gap-1.5 text-xs text-muted-foreground outline-none [&::-webkit-details-marker]:hidden">
        <ChevronRight className="size-4 transition-transform group-open:rotate-90" />
        {title}
      </summary>
      <div className="mt-3 max-h-60 space-y-3 overflow-auto">
        {[...groups].sort(([a], [b]) => a.localeCompare(b, undefined, { numeric: true })).map(([version, group]) => (
          <div key={version} className="space-y-1.5">
            <div className="text-xs text-muted-foreground">v{version} · {group.length} 台</div>
            <div className="flex flex-wrap gap-1.5">
              {group.map((n) => (
                <Badge key={n.id} variant="secondary" className={`font-normal ${n.online ? "" : "opacity-50"}`} title={n.online ? undefined : "离线"}>
                  {n.name}
                </Badge>
              ))}
            </div>
          </div>
        ))}
      </div>
    </details>
  )
}

function CopyCommand({ command, label = "复制命令" }: { command: string; label?: string }) {
  return (
    <>
      <Command>{command}</Command>
      <div>
        <Button size="sm" variant="secondary" onClick={() => copy(command)}>
          <Copy className="size-4" /> {label}
        </Button>
      </div>
    </>
  )
}

/** The 增强版 tab of the update page: its own releases, its own nodes, its own command. */
export function EnhancedUpdate({ nodes, fork }: { nodes: Node[]; fork: ForkAgents | undefined }) {
  const [chosen, setSource] = useState<Source | null>(null)
  const source = chosen ?? defaultSource(fork)
  const target = sourceVersion(fork, source)
  const t = tally(nodes, target)
  const command = enhancedUpgradeCommand(source, target)
  // Kept installers from 1.3.0.1 predate --upgrade; the installation command takes them over once.
  const legacy = nodes.filter((n) => n.agent_version === "1.3.0.1")
  const relayBehind = !!fork?.linux_relay && !!fork.linux_latest && behind(fork.linux_relay, fork.linux_latest)
  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <TallyLine t={t} target={target} what={source === "hub" ? "Hub 中转" : "GitHub 最新"} />
      </div>
      <SourcePicker fork={fork} value={source} onPick={setSource} />
      {relayBehind && (
        <p className="text-xs leading-relaxed text-muted-foreground">
          GitHub 已发布 v{fork?.linux_latest}；这个 hub 中转的是 v{fork?.linux_relay}，固定在 hub 版本里，要等之后的 hub 版本才会更新。
          能连上 GitHub 的节点可以选 GitHub 来源直接升级。
        </p>
      )}
      {command && t.outdated.length > 0 && (
        <>
          <p className="text-xs leading-relaxed text-muted-foreground">
            以 root 在每台待升级的增强版机器上执行一次。只运行机器上已校验过的安装器：它下载发布、用已安装 agent 内置的公钥校验，拒绝降级，保留暴露面采集设置；已是最新则直接结束，不重启。
            不会更换版本：在官方 agent 的机器上执行只会提示改用安装命令。
          </p>
          <CopyCommand command={command} />
        </>
      )}
      {legacy.length > 0 && (
        <p className="text-xs leading-relaxed text-muted-foreground">
          {legacy.map((n) => n.name).join("、")} 由 1.3.0.1 安装，机器上的安装器还没有更新命令：请先用该节点「安装」里「Linux 增强版」页的命令更新一次，之后即可用上面的命令。
        </p>
      )}
      <NodesByVersion nodes={t.outdated} title="待升级的节点" />
      <NodesByVersion nodes={t.unknown} title="版本未知的节点" />
    </div>
  )
}

/** The Windows tab: the agent this hub bundles against what is published, and Windows nodes alone. */
export function WindowsUpdate({ nodes, fork, bundle, command }: {
  nodes: Node[]
  fork: ForkAgents | undefined
  bundle: { version: string; source: string } | null | undefined
  command: string
}) {
  if (bundle === null) return <p className="text-xs text-muted-foreground">这个 hub 没有内置 Windows agent。</p>
  const target = bundle?.version ?? ""
  const t = tally(nodes, target)
  const newer = !!target && !!fork?.windows_latest && behind(target, fork.windows_latest)
  return (
    <div className="space-y-3">
      <TallyLine t={t} target={target} what="内置" />
      {newer && (
        <p className="text-xs leading-relaxed text-muted-foreground">
          GitHub 已发布 Windows agent v{fork?.windows_latest}；这个 hub 内置并提供的是 v{target}，更新命令安装的也是 v{target}。换用内置新版本的 hub 后才能更新到 v{fork?.windows_latest}。
        </p>
      )}
      {command && t.outdated.length > 0 && (
        <>
          <p className="text-xs leading-relaxed text-muted-foreground">
            在每台 Windows 机器的管理员 PowerShell 中执行一次。不含凭证，保留机器上已有的配置和暴露面采集设置；已是此版本则直接结束，不重启服务。
          </p>
          <CopyCommand command={command} />
        </>
      )}
      <NodesByVersion nodes={t.outdated} title="待升级的节点" />
    </div>
  )
}

export { editionOf }
