// Enhanced fork (Phase 11): the 资产 page's 服务清单 with each service's
// software, version and how it is reached. The list itself is still the
// asset record's (name, note); the structured part is saved beside it through
// PUT /api/assets/{id}/services, so an older hub reads the record unchanged.
import { useState } from "react"
import { ChevronDown, ChevronRight, Plus, X } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"

import { ACCESS, EMPTY_META, IMPORTANCE, INSTALLS, type ServiceMeta, VERSION_SOURCES, versionStatus } from "@/lib/services"
import type { AssetDraft } from "@/pages/AssetTab"

const dateOf = (ts: number) => (ts ? new Date(ts * 1000).toISOString().slice(0, 10) : "")
const tsOf = (d: string) => (d ? Math.floor(Date.parse(`${d}T00:00:00Z`) / 1000) : 0)

function Pick({ label, value, options, onPick }: { label: string; value: string; options: [string, string][]; onPick: (v: string) => void }) {
  return (
    <label className="space-y-1 text-xs text-muted-foreground">
      <span>{label}</span>
      <Select value={value || "_"} onValueChange={(v) => onPick(v === "_" ? "" : v)}>
        <SelectTrigger className="h-8 w-full text-sm text-foreground"><SelectValue /></SelectTrigger>
        <SelectContent>
          {options.map(([k, l]) => <SelectItem key={k || "_"} value={k || "_"}>{l}</SelectItem>)}
        </SelectContent>
      </Select>
    </label>
  )
}

function Text({ label, value, max, placeholder, onChange }: { label: string; value: string; max: number; placeholder?: string; onChange: (v: string) => void }) {
  return (
    <label className="space-y-1 text-xs text-muted-foreground">
      <span>{label}</span>
      <Input className="h-8 text-sm text-foreground" maxLength={max} value={value} placeholder={placeholder} onChange={(e) => onChange(e.target.value)} />
    </label>
  )
}

function Details({ m, onChange }: { m: ServiceMeta; onChange: (m: ServiceMeta) => void }) {
  const set = <K extends keyof ServiceMeta>(k: K, v: ServiceMeta[K]) => onChange({ ...m, [k]: v })
  const status = versionStatus(m, Math.floor(Date.now() / 1000))
  return (
    <div className="ml-6 space-y-2 rounded-md border bg-muted/30 p-3">
      <div className="grid gap-2 sm:grid-cols-3">
        <Text label="软件 / 项目" value={m.software} max={60} placeholder="如 Vaultwarden" onChange={(v) => set("software", v)} />
        <Pick label="安装方式" value={m.install} options={INSTALLS} onPick={(v) => set("install", v)} />
        <Pick label="重要程度" value={m.importance} options={IMPORTANCE} onPick={(v) => set("importance", v)} />
        <Text label="版本" value={m.version} max={40} placeholder="如 1.32.0（不是 latest）" onChange={(v) => set("version", v)} />
        <Pick label="版本来源" value={m.version_source} options={VERSION_SOURCES} onPick={(v) => set("version_source", v)} />
        <label className="space-y-1 text-xs text-muted-foreground">
          <span>最后核实</span>
          <Input type="date" className="h-8 text-sm text-foreground" value={dateOf(m.verified_at)} onChange={(e) => set("verified_at", tsOf(e.target.value))} />
        </label>
        {m.install === "docker" && (
          <>
            <Text label="镜像" value={m.image} max={200} placeholder="vaultwarden/server:1.32.0" onChange={(v) => set("image", v)} />
            <div className="sm:col-span-2">
              <Text label="镜像摘要（docker inspect 得到的 sha256）" value={m.digest} max={80} placeholder="sha256:…" onChange={(v) => set("digest", v)} />
            </div>
          </>
        )}
        <Pick label="访问方式（手动声明）" value={m.access} options={ACCESS} onPick={(v) => set("access", v)} />
        <div className="sm:col-span-2">
          <Text label="官方项目或安全公告链接" value={m.reference} max={200} placeholder="https://…" onChange={(v) => set("reference", v)} />
        </div>
      </div>
      <p className={`text-xs ${status.tone}`}>
        {status.label}
        {status.notes.length > 0 && <span className="text-muted-foreground">：{status.notes.join("；")}</span>}
      </p>
    </div>
  )
}

/** The 服务清单 section: one row per service, each with its details folded away. */
export function ServiceList({ asset }: { asset: AssetDraft }) {
  const draft = asset.draft!
  const { meta, setServices, facts } = asset
  const [open, setOpen] = useState<number | null>(null)
  const rows = draft.services
  const update = (services: typeof rows, list: ServiceMeta[]) => setServices(services, list)
  return (
    <section className="space-y-2">
      <h3 className="text-sm font-medium">服务清单</h3>
      <p className="text-xs text-muted-foreground">
        手动维护这台机器上跑的服务和版本。不要填写密码、令牌等凭据。
        {facts && <> 本机：{facts.os || "系统未知"}{facts.kernel ? `，内核 ${facts.kernel}` : ""}{facts.agent_version ? `，agent ${facts.agent_version}` : ""}（由 agent 上报）。</>}
      </p>
      {rows.map((s, i) => (
        <div key={i} className="space-y-2">
          <div className="flex gap-2">
            <Button type="button" variant="ghost" size="icon" aria-label={open === i ? "收起详情" : "展开详情"} onClick={() => setOpen(open === i ? null : i)}>
              {open === i ? <ChevronDown /> : <ChevronRight />}
            </Button>
            <Input
              aria-label="服务名称"
              className="w-40 shrink-0"
              maxLength={40}
              value={s.name}
              placeholder="如 Vaultwarden"
              onChange={(ev) => update(rows.map((x, j) => (j === i ? { ...x, name: ev.target.value } : x)), meta)}
            />
            <Input
              aria-label="服务说明"
              maxLength={200}
              value={s.note}
              placeholder="说明（可选）"
              onChange={(ev) => update(rows.map((x, j) => (j === i ? { ...x, note: ev.target.value } : x)), meta)}
            />
            <Button
              type="button" variant="ghost" size="icon" aria-label="移除"
              onClick={() => { setOpen(null); update(rows.filter((_, j) => j !== i), meta.filter((_, j) => j !== i)) }}
            >
              <X />
            </Button>
          </div>
          {open === i && <Details m={meta[i] ?? EMPTY_META} onChange={(m) => update(rows, rows.map((_, j) => (j === i ? m : meta[j] ?? EMPTY_META)))} />}
        </div>
      ))}
      {rows.length < 30 && (
        <Button type="button" variant="outline" size="sm" onClick={() => update([...rows, { name: "", note: "" }], [...meta, EMPTY_META])}>
          <Plus /> 添加服务
        </Button>
      )}
    </section>
  )
}
