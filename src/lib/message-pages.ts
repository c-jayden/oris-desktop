// Maintain scoped message pages and ignore responses from superseded requests.
import { useCallback, useEffect, useRef, useState } from "react"
import { api, type Job, type MessageQuery } from "./api"
import { errorText } from "./presentation"

type PageState = {
  scope: string
  items: Job[]
  next: [number, string] | null
  pages: number
}
export function useMessagePages(
  query: MessageQuery,
  enabled: boolean,
  version: number
) {
  const scope = JSON.stringify(query)
  const [page, setPage] = useState<PageState>({
    scope,
    items: [],
    next: null,
    pages: 0,
  })
  const [busy, setBusy] = useState(false)
  const [failure, setFailure] = useState({ scope, message: "" })
  const error = enabled && failure.scope === scope ? failure.message : ""
  const epoch = useRef({ value: 0 })
  const current = useRef(page)
  useEffect(() => {
    current.current = page
  }, [page])
  const load = useCallback(
    async (append: boolean) => {
      if (!enabled) return
      // Only the latest request may publish a page after the filter or history lock changes.
      const token = ++epoch.current.value
      setBusy(true)
      const previous =
        current.current.scope === scope ? current.current : undefined
      try {
        const criteria = JSON.parse(scope) as MessageQuery
        let cursor = append ? (previous?.next ?? undefined) : undefined
        let items: Job[] = append ? (previous?.items ?? []) : []
        const desired = append ? 1 : Math.max(1, previous?.pages ?? 1)
        let requests = 0,
          pages = append ? (previous?.pages ?? 0) : 0
        do {
          const result = await api.messages({
            ...criteria,
            before: cursor,
            limit: 50,
          })
          requests++
          pages++
          if (token !== epoch.current.value) return
          items = Array.from(
            new Map(
              [...items, ...result.items].map((item) => [item.id, item])
            ).values()
          )
          cursor = result.next ?? undefined
          // A bounded server scan may return an empty page with a continuation.
          if (!result.items.length) break
        } while (cursor && requests < desired)
        if (token === epoch.current.value) {
          setPage({ scope, items, next: cursor ?? null, pages })
          setFailure({ scope, message: "" })
        }
      } catch (failure) {
        if (token === epoch.current.value) {
          setFailure({ scope, message: errorText(failure) })
          if (!append) setPage({ scope, items: [], next: null, pages: 0 })
        }
      } finally {
        if (token === epoch.current.value) setBusy(false)
      }
    },
    [enabled, scope]
  )
  useEffect(() => {
    let active = true
    const tracker = epoch.current
    queueMicrotask(() => {
      if (!active) return
      if (enabled) void load(false)
      else {
        setPage({ scope, items: [], next: null, pages: 0 })
        setBusy(false)
        setFailure({ scope, message: "" })
      }
    })
    return () => {
      active = false
      tracker.value++
    }
  }, [load, version, enabled, scope])
  return {
    items: enabled && page.scope === scope ? page.items : [],
    next: enabled && page.scope === scope ? page.next : null,
    busy,
    // An empty result is loaded data too; background refreshes must not replace it.
    loading: enabled && (page.scope !== scope || page.pages === 0) && !error,
    error,
    loadMore: () => load(true),
    reload: () => load(false),
  }
}
