// Enhanced fork: the node editor's 资产 page. Its draft is held here and saved
// by the editor's one 保存 button, after the node itself, through
// PUT /api/assets/{id}. Cost is never entered here: it is the 计费 page's price
// and cycle, read live from the editor so the figures follow what is typed.
import { useEffect, useMemo, useState } from "react"
import { Plus, X } from "lucide-react"

import { Field, OptionRow, Segments, TEXT_BOX } from "@/components/common"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"

import { api } from "@/lib/api"
import {
  type Asset,
  economics,
  INTENTS,
  type Listed,
  listedWithDefaults,
  type Intent,
  PURPOSES,
  RECOVERY_CYCLES,
  round2,
  STATUS_LABEL,
  UNUSED,
  withDefaults,
} from "@/lib/assets"
import { money } from "@/lib/format"
import { useSettings } from "@/lib/settings"

/** Every stored record as listed, by node id, with defaults filled in. */
export async function loadAssets(): Promise<Record<number, Listed>> {
  const { assets } = await api<{ assets: Record<string, Partial<Listed>> }>("/assets")
  return Object.fromEntries(Object.entries(assets).map(([id, a]) => [Number(id), listedWithDefaults(a)]))
}

/** One node's whole record, free text included; the defaults when it has none. */
export async function loadAsset(id: number): Promise<Asset> {
  const { asset } = await api<{ asset: Partial<Asset> }>(`/assets/${id}`)
  return withDefaults(asset)
}

/**
 * The record being edited, the tags in use on other nodes for suggestions, and
 * a save that sends it only when it changed. Loaded when the editor opens, not
 * when the page is first shown, so a failure to load is visible on the page
 * that needs it and never blocks saving the node.
 */
export function useAssetDraft(id: number) {
  const [draft, setDraft] = useState<Asset | null>(null)
  const [error, setError] = useState("")
  const [used, setUsed] = useState<string[]>([])
  // The record as last loaded or saved, to tell an edit from none.
  const [loaded, setLoaded] = useState("")
  useEffect(() => {
    Promise.all([loadAsset(id), loadAssets()]).then(
      ([mine, all]) => {
        setLoaded(JSON.stringify(mine))
        setDraft(mine)
        setUsed([...new Set(Object.values(all).flatMap((a) => a.purposes))])
      },
      (e: Error) => setError(e.message),
    )
  }, [id])
  const dirty = !!draft && JSON.stringify(draft) !== loaded
  return {
    draft,
    setDraft,
    error,
    used,
    dirty,
    async save() {
      if (!draft || !dirty) return
      // What was left blank is dropped rather than refused: a recovery switched
      // on and off again without an amount, an empty service row.
      const r = draft.recovery
      const body: Asset = {
        ...draft,
        recovery: r && (r.enabled || r.amount > 0) ? r : null,
        services: draft.services.filter((s) => s.name.trim() || s.note.trim()),
      }
      await api(`/assets/${id}`, { method: "PUT", body: JSON.stringify(body) })
      setLoaded(JSON.stringify(draft))
    },
  }
}

const fmt = (amount: number | null, currency: string) => (amount === null ? "—" : money(round2(amount), currency))

export function AssetFields({ draft, setDraft, used, price, currency, cycle }: {
  draft: Asset
  setDraft: (a: Asset) => void
  used: string[]
  /** The 计费 page's values as typed. */
  price: number
  currency: string
  cycle: string
}) {
  // Unknown until the settings load, so no warning flashes for a hub that has it off.
  const settings = useSettings(true).s
  const autoRenew = settings ? settings.auto_renew !== "off" : false
  const set = <K extends keyof Asset>(k: K, v: Asset[K]) => setDraft({ ...draft, [k]: v })
  const [tag, setTag] = useState("")
  const suggestions = useMemo(() => [...new Set([...PURPOSES, ...used])], [used])
  const unused = draft.purposes.includes(UNUSED)

  // 暂无用途 stands alone, as the hub requires: picking it clears the rest,
  // and picking another purpose clears it.
  const toggle = (p: string) => {
    if (draft.purposes.includes(p)) return set("purposes", draft.purposes.filter((x) => x !== p))
    if (p === UNUSED) return set("purposes", [UNUSED])
    if (draft.purposes.length >= 8) return
    set("purposes", [...draft.purposes.filter((x) => x !== UNUSED), p])
  }
  const addTag = () => {
    const t = tag.trim().slice(0, 16)
    if (t && !draft.purposes.includes(t)) toggle(t)
    setTag("")
  }

  const e = economics({ price, currency: currency.toUpperCase(), billing_cycle: cycle }, draft)
  const r = draft.recovery
  const setRecovery = (patch: Partial<NonNullable<Asset["recovery"]>>) =>
    set("recovery", { enabled: true, amount: 0, currency: currency.toUpperCase() || "USD", cycle: "monthly", note: "", ...r, ...patch })

  return (
    <div className="space-y-5">
      <section className="space-y-2">
        <h3 className="text-sm font-medium">用途</h3>
        <div className="flex flex-wrap gap-1.5">
          {[...suggestions, ...draft.purposes.filter((p) => !suggestions.includes(p))].map((p) => {
            const on = draft.purposes.includes(p)
            return (
              <button
                key={p}
                type="button"
                aria-pressed={on}
                onClick={() => toggle(p)}
                className={`rounded-full border px-2.5 py-0.5 text-xs transition-colors ${on ? "border-foreground bg-foreground text-background" : "text-foreground/70 hover:border-foreground/40 hover:text-foreground"}`}
              >
                {p}
              </button>
            )
          })}
        </div>
        <div className="flex gap-2">
          <Input
            value={tag}
            maxLength={16}
            onChange={(ev) => setTag(ev.target.value)}
            onKeyDown={(ev) => { if (ev.key === "Enter") { ev.preventDefault(); addTag() } }}
            placeholder="自定义用途，回车添加"
            className="max-w-56"
          />
          <Button type="button" variant="outline" size="sm" onClick={addTag} disabled={!tag.trim()}>
            <Plus /> 添加
          </Button>
        </div>
        <p className="text-xs text-muted-foreground">
          可多选。不选为「未分类」；「{UNUSED}」需手动选择，且不能与其他用途同时存在。
        </p>
      </section>

      <div className="grid gap-3 sm:grid-cols-2">
        <OptionRow title="重要节点" hint="利用率再低也有价值，如密码库、反代、备份、备用线路" toggle>
          <Switch checked={draft.important} onCheckedChange={(v) => set("important", v)} />
        </OptionRow>
        <Field label="商家" hint="仅管理员可见">
          <Input value={draft.provider} maxLength={40} onChange={(ev) => set("provider", ev.target.value)} placeholder="如 Example Cloud" />
        </Field>
      </div>

      <section className="space-y-2">
        <h3 className="text-sm font-medium">续费意向</h3>
        <Segments<Intent> label="续费意向" options={INTENTS} value={draft.intent} onPick={(v) => set("intent", v)} />
        <p className="text-xs text-muted-foreground">仅作记录和提醒，不会自动续费、取消或删除任何东西。</p>
        {draft.intent === "drop" && autoRenew && (
          <p className="text-xs text-amber-600 dark:text-amber-400">
            「设置」里的自动顺延已开启：到期后若节点仍在线，hub 会自动顺延到期日，与「到期不续」不一致。需要时请关闭自动顺延。
          </p>
        )}
      </section>

      <section className="space-y-3 rounded-lg border bg-muted/30 p-3">
        <div className="flex items-center justify-between gap-4">
          <div>
            <h3 className="text-sm font-medium">预期回血</h3>
            <p className="text-xs text-muted-foreground">出租、共享转发等预计的周期性收入，不是实际到账记录</p>
          </div>
          <Switch
            aria-label="启用预期回血"
            checked={!!r?.enabled}
            onCheckedChange={(v) => (r || v ? setRecovery({ enabled: v }) : undefined)}
          />
        </div>
        {r && (
          <div className={`grid grid-cols-2 gap-3 sm:grid-cols-4 ${r.enabled ? "" : "opacity-60"}`}>
            <Field label="金额">
              <Input
                type="number"
                min="0"
                step="0.01"
                value={r.amount || ""}
                onChange={(ev) => setRecovery({ amount: Number(ev.target.value) || 0 })}
              />
            </Field>
            <Field label="货币">
              <Input
                maxLength={3}
                className="uppercase"
                spellCheck={false}
                value={r.currency}
                onChange={(ev) => setRecovery({ currency: ev.target.value.toUpperCase() })}
              />
            </Field>
            <Field label="周期">
              <Select value={r.cycle} onValueChange={(v) => setRecovery({ cycle: v })}>
                <SelectTrigger className="w-full"><SelectValue /></SelectTrigger>
                <SelectContent position="popper">
                  {RECOVERY_CYCLES.map((c) => <SelectItem key={c.key} value={c.key}>{c.label}</SelectItem>)}
                </SelectContent>
              </Select>
            </Field>
            <Field label="说明">
              <Input value={r.note} maxLength={100} onChange={(ev) => setRecovery({ note: ev.target.value })} placeholder="如 出租 1 核" />
            </Field>
          </div>
        )}
        <Economy e={e} price={price} free={draft.free} onFree={(v) => set("free", v)} />
      </section>

      <section className="space-y-2">
        <h3 className="text-sm font-medium">服务清单</h3>
        <p className="text-xs text-muted-foreground">手动维护这台机器上跑的服务。不要填写密码、令牌等凭据。</p>
        {draft.services.map((s, i) => (
          <div key={i} className="flex gap-2">
            <Input
              aria-label="服务名称"
              className="w-40 shrink-0"
              maxLength={40}
              value={s.name}
              placeholder="如 Vaultwarden"
              onChange={(ev) => set("services", draft.services.map((x, j) => (j === i ? { ...x, name: ev.target.value } : x)))}
            />
            <Input
              aria-label="服务说明"
              maxLength={200}
              value={s.note}
              placeholder="说明（可选）"
              onChange={(ev) => set("services", draft.services.map((x, j) => (j === i ? { ...x, note: ev.target.value } : x)))}
            />
            <Button type="button" variant="ghost" size="icon" aria-label="移除" onClick={() => set("services", draft.services.filter((_, j) => j !== i))}>
              <X />
            </Button>
          </div>
        ))}
        {draft.services.length < 30 && (
          <Button type="button" variant="outline" size="sm" onClick={() => set("services", [...draft.services, { name: "", note: "" }])}>
            <Plus /> 添加服务
          </Button>
        )}
      </section>

      <Field label="私有备注" hint="仅管理员可见，最多 1000 字">
        <textarea
          className={`${TEXT_BOX} min-h-20 text-sm`}
          maxLength={1000}
          value={draft.notes}
          onChange={(ev) => set("notes", ev.target.value)}
        />
      </Field>
      {unused && draft.important && (
        <p className="text-xs text-amber-600 dark:text-amber-400">同时标记了「重要节点」和「{UNUSED}」，请确认。</p>
      )}
    </div>
  )
}

/** The live figures: what the node costs and brings back per month, and the difference. */
function Economy({ e, price, free, onFree }: {
  e: ReturnType<typeof economics>
  price: number
  free: boolean
  onFree: (v: boolean) => void
}) {
  const cost = e.cost
  return (
    <div className="space-y-2 border-t pt-3 text-sm">
      {!(price > 0) && (
        <label className="flex cursor-pointer items-center justify-between gap-4">
          <span>
            <span className="block">确认为免费机器</span>
            <span className="block text-xs text-muted-foreground">「计费」里价格为空时，未确认的按「未填成本」处理，不计入合计</span>
          </span>
          <Switch checked={free} onCheckedChange={onFree} />
        </label>
      )}
      <div className="tnum grid grid-cols-2 gap-x-4 gap-y-1 sm:grid-cols-4">
        <Figure label="月均成本">
          {cost.state === "unknown" ? <span className="text-near">未填成本</span>
            : cost.state === "once" ? "一次性"
            : cost.state === "unsupported" ? "周期无法识别"
            : fmt(cost.monthly, cost.currency)}
        </Figure>
        <Figure label="月均回血">{e.recovery ? fmt(e.recovery.monthly, e.recovery.currency) : "—"}</Figure>
        <Figure label="每月净支出">
          {e.net === null ? "—" : e.net < 0
            ? <span className="text-emerald-600 dark:text-emerald-400">净回血 {fmt(-e.net, cost.currency)}</span>
            : fmt(e.net, cost.currency)}
        </Figure>
        <Figure label="回血覆盖率">{e.ratio === null ? "—" : `${Math.round(e.ratio * 100)}%`}</Figure>
      </div>
      {e.status === "mixed" && (
        <p className="text-xs text-muted-foreground">成本是 {cost.currency}，回血是 {e.recovery!.currency}。不做汇率换算，所以不计算净支出和覆盖率。</p>
      )}
      {e.status === "nocost" && <p className="text-xs text-muted-foreground">成本未知、一次性或周期无法识别，无法计算净支出。</p>}
      {e.status !== "none" && e.status !== "mixed" && e.status !== "nocost" && (
        <p className="text-xs text-muted-foreground">{STATUS_LABEL[e.status]}。按月折算，年付等不代表每月实际付款。</p>
      )}
    </div>
  )
}

function Figure({ label, children }: { label: string; children: React.ReactNode }) {
  return (
    <div>
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="font-medium">{children}</div>
    </div>
  )
}
