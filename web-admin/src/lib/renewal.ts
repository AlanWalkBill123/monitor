// Enhanced fork: expiry semantics shared by the node list's filters and the
// dashboard, so the two never disagree about which nodes are expired or due.
//
// Relative imports with extensions, so `node` can run the tests directly.
import type { Node } from "./api.ts"
import { addMonths, cycleMonths } from "./format.ts"

/**
 * Days ahead that count as expiring soon: the `notify_expiry` setting. Unset,
 * or 0 (expiry notifications switched off), falls back to upstream's default of
 * 7, as the node list always has.
 */
export const expiryWindow = (setting: unknown): number => Number(setting) || 7

type Dated = Pick<Node, "expires_in">

/** Past its expiry date on the node's billing calendar. `expires_in` is computed by the hub. */
export const isExpired = (n: Dated) => n.expires_in !== null && n.expires_in < 0

/** Not yet expired, due within `days`. Today counts (0 days left). */
export const isExpiring = (n: Dated, days: number) => n.expires_in !== null && n.expires_in >= 0 && n.expires_in <= days

/** Expired, or due within `days`: what the renewal reminders list. */
export const needsRenewal = (n: Dated, days: number) => isExpired(n) || isExpiring(n, days)

/**
 * The date one more paid cycle moves the expiry to. This is the same calculation
 * the node form's 续期 button runs. Null when there is nothing to renew by: no
 * date, a one-off plan, or a cycle the panel does not recognise.
 */
export function nextExpiry(n: Pick<Node, "billing_cycle" | "expires_at">): string | null {
  const months = cycleMonths(n.billing_cycle)
  if (!n.expires_at || !Number.isInteger(months) || months <= 0) return null
  return addMonths(n.expires_at, months)
}

/** Most overdue first, then the soonest due. Ties go by name, so the list does not reshuffle between pushes. */
export function byUrgency<T extends Pick<Node, "expires_in" | "name" | "id">>(nodes: T[]): T[] {
  return [...nodes].sort(
    (a, b) => (a.expires_in ?? Infinity) - (b.expires_in ?? Infinity) || a.name.localeCompare(b.name, "zh-CN") || a.id - b.id,
  )
}

export type Urgency = "expired" | "today" | "soon" | "upcoming"

/** Three days or fewer counts as urgent. That leaves time to pay before the provider suspends the server. */
export function urgency(days: number): Urgency {
  return days < 0 ? "expired" : days === 0 ? "today" : days <= 3 ? "soon" : "upcoming"
}

export function dueText(days: number): string {
  return days < 0 ? `已过期 ${-days} 天` : days === 0 ? "今天到期" : `还剩 ${days} 天`
}

/**
 * Why a renewal confirmed against `seen` must not be written, given the hub's
 * current copy `fresh`, or null when it may be.
 *
 * The write sends an absolute date computed from `seen`. A node changed in the
 * meantime is refused rather than renewed on top of the change. That covers
 * another tab or a second click that already renewed it, a date or cycle edited
 * in the node form, and auto-renew rolling it forward.
 */
export function staleReason(
  seen: Pick<Node, "expires_at" | "billing_cycle">,
  fresh: Pick<Node, "expires_at" | "billing_cycle"> | undefined,
): string | null {
  if (!fresh) return "节点已被删除"
  if (fresh.expires_at !== seen.expires_at) {
    return `到期时间已在别处改为 ${fresh.expires_at ?? "未设置"}，这次没有续费，请核对后再操作`
  }
  if (fresh.billing_cycle !== seen.billing_cycle) return "付款周期已在别处修改，这次没有续费，请核对后再操作"
  return null
}
