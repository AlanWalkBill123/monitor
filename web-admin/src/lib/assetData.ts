// Enhanced fork: loading asset records, recovery books and exchange rates
// from the hub's admin routes (src/assets.rs, src/recovery.rs,
// src/finance.rs). The arithmetic is in lib/assets.ts.
import { useCallback, useEffect, useMemo, useState } from "react"

import { api } from "@/lib/api"
import {
  type Asset,
  type Book,
  EMPTY_BOOK,
  type FxState,
  type Listed,
  type ListedProject,
  listedWithDefaults,
  type Rates,
  ratesFrom,
  today,
  withDefaults,
} from "@/lib/assets"

/** Every node's listed record with its projects, by node id, defaults filled in. */
export async function loadAssets(): Promise<Record<number, Listed>> {
  const { assets, recovery } = await api<{
    assets: Record<string, Partial<Listed>>
    recovery?: Record<string, { version: number; projects: ListedProject[] }>
  }>("/assets")
  const ids = new Set([...Object.keys(assets), ...Object.keys(recovery ?? {})])
  return Object.fromEntries([...ids].map((id) => [Number(id), listedWithDefaults(assets[id], recovery?.[id])]))
}

/** One node's whole main record, free text included; the defaults when it has none. */
export async function loadAsset(id: number): Promise<Asset> {
  const { asset } = await api<{ asset: Partial<Asset> }>(`/assets/${id}`)
  return withDefaults(asset)
}

/** One node's projects and payment history. */
export async function loadBook(id: number): Promise<Book> {
  const { book } = await api<{ book: Partial<Book> }>(`/assets/${id}/recovery`)
  return { ...EMPTY_BOOK, ...book }
}

export function useAssets() {
  const [assets, setAssets] = useState<Record<number, Listed> | null>(null)
  const [error, setError] = useState("")
  const reload = useCallback(() => {
    loadAssets().then(
      (a) => { setAssets(a); setError("") },
      (e: Error) => setError(e.message),
    )
  }, [])
  useEffect(reload, [reload])
  return { assets, error, reload }
}

/**
 * The base currency, the rates and the reminder settings. Until they load,
 * `rates` holds no rate at all, so nothing converts and nothing is guessed.
 */
export function useFx(): { fx: FxState | null; rates: Rates; error: string; reload: () => void } {
  const [fx, setFx] = useState<FxState | null>(null)
  const [error, setError] = useState("")
  const reload = useCallback(() => {
    api<FxState>("/assets/config").then(
      (f) => { setFx(f); setError("") },
      (e: Error) => setError(e.message),
    )
  }, [])
  useEffect(reload, [reload])
  const rates = useMemo(() => ratesFrom(fx, today()), [fx])
  return { fx, rates, error, reload }
}
