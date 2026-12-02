// Enhanced fork: the switch for the hub rolling online nodes' expiry dates
// forward. It is saved on its own, as soon as it is flipped: a separate card
// keeps the change to upstream's settings form to the one line that places it.
import { useState } from "react"

import { Card } from "@/components/ui/card"

import { SwitchRow } from "@/components/common"
import { useSettings } from "@/lib/settings"

export function AutoRenewCard() {
  const { s, set, save } = useSettings()
  const [busy, setBusy] = useState(false)
  if (!s) return null
  // Unset is on, as upstream behaves.
  const on = s.auto_renew !== "off"
  return (
    <Card className="gap-4 p-5">
      <SwitchRow
        label="在线节点自动顺延到期时间"
        hint={on ? "开启：节点过了到期日仍在线，hub 视为已续费，按付款周期顺延" : "关闭：到期时间只在手动修改或点「已续费」时变化"}
        helpWidth="max-w-66 min-[408px]:max-w-94"
        help={
          <>
            <p>开启时（默认），过了到期日仍在上报的节点每 15 分钟检查一次，到期时间按付款周期往后推，并发「已自动续期」通知。</p>
            <p>节点在线不代表账单已付。关闭后过期节点保持「已过期」，留在总览的续费提醒里，每天的到期汇总也会单独列出，直到手动续费。</p>
            <p>关闭不会改动任何已有的到期时间。</p>
          </>
        }
        checked={on}
        onChange={async (v) => {
          if (busy) return
          setBusy(true)
          const next = v ? "on" : "off"
          if (await save({ auto_renew: next }, v ? "已开启自动顺延" : "已关闭自动顺延")) set("auto_renew", next)
          setBusy(false)
        }}
      />
    </Card>
  )
}
