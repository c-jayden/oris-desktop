import { t } from "@/lib/i18n"
// Load detail pages with revision guards and preserve expanded content across unchanged refreshes.
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { api, type MessageDetail } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import { useEffect, useRef, useState } from "react"

import { Detail } from "./inbox-detail"

export function RemoteDetail({
  id,
  history,
}: {
  id: string
  history: boolean
}) {
  const { contentVersion, ready, snapshot } = useWorkspace()
  const [state, setState] = useState<{
    id: string
    value: MessageDetail
  } | null>(null)
  const [error, setError] = useState("")
  const [busy, setBusy] = useState(false)
  const [moreError, setMoreError] = useState("")
  const epoch = useRef({ value: 0 })
  const [attempt, setAttempt] = useState(0)
  const enabled = ready && !snapshot.history_lock.locked
  useEffect(() => {
    const tracker = epoch.current
    const token = ++tracker.value
    let active = true
    if (!enabled)
      queueMicrotask(() => {
        if (active) setState(null)
      })
    if (enabled)
      void api
        .messageDetail(id)
        .then((value) => {
          if (active && token === epoch.current.value) {
            setState((current) => ({
              id,
              value:
                current?.id === id && current.value.revision === value.revision
                  ? {
                      ...value,
                      events: current.value.events,
                      events_next: current.value.events_next,
                      original_next: current.value.original_next,
                      job: {
                        ...value.job,
                        original_text: current.value.job.original_text,
                        mail_presentations:
                          current.value.job.mail_presentations,
                      },
                    }
                  : value,
            }))
            setError("")
            setMoreError("")
            setBusy(false)
          }
        })
        .catch((failure) => {
          if (active && token === epoch.current.value) {
            setState(null)
            setError(errorText(failure))
            setBusy(false)
          }
        })
    return () => {
      active = false
      tracker.value++
    }
  }, [id, contentVersion, enabled, attempt])
  const detail = enabled && state?.id === id ? state.value : null
  const more = async (original: boolean) => {
    if (!detail || busy) return
    const token = epoch.current.value
    setBusy(true)
    setMoreError("")
    try {
      if (original && detail.original_next !== null) {
        const page = await api.messageText(
          id,
          detail.original_next,
          detail.revision
        )
        if (token === epoch.current.value)
          setState({
            id,
            value: {
              ...detail,
              job: {
                ...detail.job,
                original_text: detail.job.original_text + page.text,
              },
              original_next: page.next,
            },
          })
      }
      if (!original && detail.events_next !== null) {
        const page = await api.messageEvents(
          id,
          detail.events_next,
          detail.revision
        )
        if (token === epoch.current.value)
          setState({
            id,
            value: {
              ...detail,
              events: Array.from(
                new Map(
                  [...detail.events, ...page.events].map((event) => [
                    event.id,
                    event,
                  ])
                ).values()
              ),
              job: {
                ...detail.job,
                mail_presentations: Array.from(
                  new Map(
                    [
                      ...(detail.job.mail_presentations ?? []),
                      ...page.presentations,
                    ].map((mail) => [mail.event_id ?? "single", mail])
                  ).values()
                ),
              },
              events_next: page.next,
            },
          })
      }
    } catch (failure) {
      if (token === epoch.current.value) setMoreError(errorText(failure))
    } finally {
      if (token === epoch.current.value) setBusy(false)
    }
  }
  if (!enabled) return null
  if (error)
    return (
      <Alert variant="destructive">
        <AlertDescription role="alert">
          {error}
          <Button
            variant="outline"
            onClick={() => setAttempt((value) => value + 1)}
          >
            {t("重试")}
          </Button>
        </AlertDescription>
      </Alert>
    )
  if (!detail)
    return (
      <p className="form-hint p-5" role="status">
        {t("正在读取消息详情…")}
      </p>
    )
  return (
    <Detail
      key={id}
      job={detail.job}
      history={history}
      loadedEvents={detail.events}
      paging={{
        sources: detail.events_next !== null,
        original: detail.original_next !== null,
        busy,
        error: moreError,
        loadSources: () => void more(false),
        loadOriginal: () => void more(true),
      }}
    />
  )
}
