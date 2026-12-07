// Enhanced fork: the admin overview. It reads only the live node list and the
// settings the panel already loads, and renews through the same
// `PUT /api/nodes/{id}` the node form saves with. There is no new endpoint and
// no new field.
import { useRef, useState } from "react"
import { CircleAlert, CircleCheck, RefreshCw } from "lucide-react"
import { toast } from "sonner"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"

import { api, type Node } from "@/lib/api"
import { bytes, cycleMonths, money, uptime } from "@/lib/format"
import { byUrgency, dueText, expiryWindow, isExpired, isExpiring, needsRenewal, nextExpiry, staleReason, urgency, type Urgency } from "@/lib/renewal"
import { useSettings } from "@/lib/settings"
import { AssetOverview } from "@/pages/Assets"
import { CollectionReminders } from "@/pages/Collections"
import { trafficTone } from "@/pages/Nodes"

const TONE: Record<Urgency, { text: string; bar: string }> = {
  expired: { text: "text-destructive", bar: "bg-destructive" },
  today: { text: "text-over", bar: "bg-over" },
  soon: { text: "text-near", bar: "bg-near" },
  upcoming: { text: "text-muted-foreground", bar: "bg-border" },
}

const NAMED: Record<number, string> = { 1: "月付", 3: "季付", 6: "半年付", 12: "年付", 24: "两年付", 36: "三年付" }

export function cycleLabel(cycle: string): string {
  const months = cycleMonths(cycle)
  if (months === 0) return "一次性"
  if (!Number.isInteger(months)) return cycle
  return NAMED[months] ?? `${months} 个月`
}

/** Whole days from `from` to `to`, both YYYY-MM-DD. */
const daysBetween = (from: string, to: string) => Math.round((Date.parse(to) - Date.parse(from)) / 86_400_000)

function Stat({ label, value, tone = "" }: { label: string; value: React.ReactNode; tone?: string }) {
  return (
    <Card className="gap-1 p-4">
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className={`tnum text-2xl font-semibold ${tone}`}>{value}</div>
    </Card>
  )
}

export function Dashboard({ nodes, refresh, go }: { nodes: Node[]; refresh: () => void; go: (to: string) => void }) {
  const settings = useSettings(true).s
  const days = expiryWindow(settings?.notify_expiry)
  const warnAt = Number(settings?.notify_traffic) || 80
  // Unknown until the settings load, so no hint flashes for a hub that has it off.
  const autoRenew = settings ? settings.auto_renew !== "off" : false
  const [renewing, setRenewing] = useState<Node | null>(null)

  const online = nodes.filter((n) => n.online).length
  const offline = nodes.length - online
  const expired = nodes.filter(isExpired).length
  const expiring = nodes.filter((n) => isExpiring(n, days)).length
  const due = byUrgency(nodes.filter((n) => needsRenewal(n, days)))

  // Offline first, then traffic over the allowance, then near it.
  const abnormal = nodes
    .map((n) => {
      const tone = trafficTone(n, warnAt)
      return { n, down: !n.online, tone, rank: !n.online ? 0 : tone === "text-over" ? 1 : 2 }
    })
    .filter((a) => a.down || a.tone)
    .sort((a, b) => a.rank - b.rank || a.n.name.localeCompare(b.n.name, "zh-CN"))

  return (
    <div className="space-y-4">
      <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 xl:grid-cols-6">
        <Stat label="节点总数" value={nodes.length} />
        <Stat label="在线" value={online} />
        <Stat label="离线" value={offline} tone={offline ? "text-over" : ""} />
        <Stat label="在线率" value={nodes.length ? `${Math.round((online * 100) / nodes.length)}%` : "—"} />
        <Stat label={`即将到期（${days} 天内）`} value={expiring} tone={expiring ? "text-near" : ""} />
        <Stat label="已过期" value={expired} tone={expired ? "text-destructive" : ""} />
      </div>

      <Card className="gap-0 p-0">
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1 border-b px-5 py-4">
          <h2 className="font-semibold">续费提醒</h2>
          <p className="text-xs text-muted-foreground">
            已过期和 {days} 天内到期的节点，最紧急的在前。天数在「通知 → 到期提醒」里设置
          </p>
          {autoRenew && (
            <p className="w-full text-xs text-muted-foreground">
              自动顺延已开启：过期后仍在线的节点会被视为已续费并自动顺延，可在「设置」中关闭
            </p>
          )}
        </div>
        {due.length === 0 ? (
          <p className="flex items-center gap-2 px-5 py-6 text-sm text-muted-foreground">
            <CircleCheck className="size-4" /> 没有需要续费的节点
          </p>
        ) : (
          <ul className="divide-y">
            {due.map((n) => {
              const left = n.expires_in!
              const tone = TONE[urgency(left)]
              const next = nextExpiry(n)
              return (
                <li key={n.id} className="relative flex flex-wrap items-center gap-x-4 gap-y-1 py-3 pr-5 pl-6">
                  <span aria-hidden className={`absolute inset-y-2 left-2 w-1 rounded-full ${tone.bar}`} />
                  <div className="min-w-0 flex-1 basis-40">
                    <div className="truncate font-medium">{n.name}</div>
                    <div className="text-xs text-muted-foreground">
                      {[n.group, cycleLabel(n.billing_cycle), n.price > 0 ? money(n.price, n.currency) : ""].filter(Boolean).join(" · ")}
                    </div>
                  </div>
                  <div className="tnum basis-28 text-sm">
                    <div className={`font-medium ${tone.text}`}>{dueText(left)}</div>
                    <div className="text-xs text-muted-foreground">{n.expires_at}</div>
                  </div>
                  <div className="ml-auto">
                    {next ? (
                      <Button size="sm" variant={left < 0 ? "default" : "outline"} onClick={() => setRenewing(n)}>
                        <RefreshCw /> 已续费
                      </Button>
                    ) : (
                      <span className="text-xs text-muted-foreground" title="一次性付费或无法识别的周期，请在节点编辑里修改到期时间">
                        在节点里改日期
                      </span>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </Card>

      <CollectionReminders nodes={nodes} go={go} />

      <AssetOverview nodes={nodes} days={days} go={go} />

      <Card className="gap-0 p-0">
        <div className="flex flex-wrap items-baseline gap-x-3 border-b px-5 py-4">
          <h2 className="font-semibold">异常节点</h2>
          <p className="text-xs text-muted-foreground">离线，或本期流量达到提醒线（{warnAt}%）</p>
        </div>
        {abnormal.length === 0 ? (
          <p className="flex items-center gap-2 px-5 py-6 text-sm text-muted-foreground">
            <CircleCheck className="size-4" /> 所有节点运行正常
          </p>
        ) : (
          <ul className="divide-y">
            {abnormal.map(({ n, down, tone }) => (
              <li key={n.id} className="flex flex-wrap items-center gap-x-4 gap-y-1 px-5 py-3">
                <div className="min-w-0 flex-1 basis-40">
                  <div className="truncate font-medium">{n.name}</div>
                  {n.group && <div className="text-xs text-muted-foreground">{n.group}</div>}
                </div>
                <div className="flex flex-wrap items-center gap-2 text-sm">
                  {down && (
                    <Badge variant="outline" className="text-over">
                      <CircleAlert />
                      {n.last_seen_ago === null ? "从未上线" : `离线 ${uptime(Math.max(n.last_seen_ago, 60))}`}
                    </Badge>
                  )}
                  {tone && (
                    <Badge variant="outline" className={tone}>
                      {tone === "text-over" ? "流量超额" : "流量预警"} · {bytes(n.month_used, undefined, n.traffic_base)} /{" "}
                      {bytes(n.traffic_limit, undefined, n.traffic_base)}
                    </Badge>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
      </Card>

      {renewing && (
        <RenewDialog
          seen={renewing}
          live={nodes.find((n) => n.id === renewing.id)}
          days={days}
          refresh={refresh}
          onClose={() => setRenewing(null)}
        />
      )}
    </div>
  )
}

/**
 * Confirms one paid cycle. `seen` is the node as it was when the dialog
 * opened. It fixes the dates shown and the date written. Concurrent changes
 * are dealt with in three layers:
 * - The live list keeps streaming while the dialog is open, and a change
 *   there disables the confirm button.
 * - On confirm, the hub's current copy is read and checked against `seen`, so
 *   a stale tab or a second click is refused.
 * - The write carries an absolute date. Two writes racing past the check
 *   therefore set the same date rather than adding two cycles.
 * A manual edit landing in the milliseconds between that read and the write
 * can still be overwritten. The hub has no conditional update to close that
 * window without an API change.
 */
export function RenewDialog({ seen, live, days, refresh, onClose }: {
  seen: Node
  live: Node | undefined
  days: number
  refresh: () => void
  onClose: () => void
}) {
  const [busy, setBusy] = useState(false)
  // A ref as well as state: two clicks inside one render both see busy=false.
  const inFlight = useRef(false)
  const next = nextExpiry(seen)!
  const left = seen.expires_in!
  const after = left + daysBetween(seen.expires_at!, next)
  const changed = staleReason(seen, live)

  async function confirm() {
    if (inFlight.current) return
    inFlight.current = true
    setBusy(true)
    try {
      const { nodes } = await api<{ nodes: Node[] }>("/nodes")
      const reason = staleReason(seen, nodes.find((n) => n.id === seen.id))
      if (reason) {
        toast.error(reason)
        refresh()
        onClose()
        return
      }
      await api(`/nodes/${seen.id}`, { method: "PUT", body: JSON.stringify({ expires_at: next }) })
      toast.success(`${seen.name} 已续费，到期时间 ${seen.expires_at} → ${next}`)
      refresh()
      onClose()
    } catch (e) {
      toast.error((e as Error).message)
    } finally {
      inFlight.current = false
      setBusy(false)
    }
  }

  return (
    <Dialog open onOpenChange={(open) => !open && !busy && onClose()}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>确认 {seen.name} 已续费</DialogTitle>
          <DialogDescription className="leading-relaxed">
            到期时间往后加一个付款周期（{cycleLabel(seen.billing_cycle)}），与节点编辑里的「续期」相同。
          </DialogDescription>
        </DialogHeader>
        <div className="tnum grid grid-cols-[auto_1fr] gap-x-4 gap-y-2 rounded-lg border bg-muted/40 p-4 text-sm">
          <span className="text-muted-foreground">当前到期</span>
          <span>
            {seen.expires_at} <span className={TONE[urgency(left)].text}>（{dueText(left)}）</span>
          </span>
          <span className="text-muted-foreground">续费后到期</span>
          <span className="font-medium">
            {next} <span className={TONE[urgency(after)].text}>（{dueText(after)}）</span>
          </span>
        </div>
        {after < 0 && (
          <p className="text-sm text-destructive">
            续一个周期后仍是过期状态。如果补交了多个周期，请在节点编辑里直接填写到期时间。
          </p>
        )}
        {after >= 0 && after <= days && (
          <p className="text-xs text-muted-foreground">新的到期时间仍在 {days} 天提醒范围内，节点会继续留在续费提醒里。</p>
        )}
        {changed && <p className="text-sm text-destructive">这个节点已在别处更新（{live ? `到期时间 ${live.expires_at ?? "未设置"}` : "已删除"}），请关闭后重新核对。</p>}
        <DialogFooter className="border-t pt-4">
          <Button variant="ghost" onClick={onClose} disabled={busy}>取消</Button>
          <Button onClick={confirm} disabled={busy || !!changed}>
            {busy ? "提交中…" : "确认已续费"}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
