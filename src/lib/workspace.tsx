import { t, setLanguage } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Share one Rust state snapshot, loading state, and action feedback across the UI.
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react"
import {
  api,
  desktopAvailable,
  previewSnapshot,
  type SettingsPatch,
  type Snapshot,
} from "@/lib/api"
import { RefreshNotice } from "@/components/oris/refresh-notice"
import { FeedbackToast } from "@/components/oris/feedback-toast"
import { errorText } from "@/lib/presentation"
import type { Confirmation } from "@/components/oris/confirm-dialog"

function clearRemoteContent(current: Snapshot): Snapshot {
  return {
    ...current,
    history_lock: {
      ...current.history_lock,
      locked: current.history_lock.enabled || current.history_lock.locked,
    },
    jobs: [],
    events: [],
    sources: [],
    automations: [],
    automation_runs: [],
    counts: current.counts ? { unspoken: 0, queued: 0, total: 0 } : undefined,
    refresh: { running: false, results: {} },
  }
}

type SuccessMessage = string | ((result: unknown) => string)

interface Workspace {
  snapshot: Snapshot
  contentVersion: number
  loading: boolean
  ready: boolean
  preview: boolean
  actionCompletion: { key: string; sequence: number } | null
  pending: Set<string>
  feedback: {
    id: number
    message: string
    error: boolean
    operation?: string
  } | null
  refresh: () => Promise<boolean>
  dismissFeedback: () => void
  setFeedbackContext: (context: string) => void
  perform: (
    key: string,
    task: () => Promise<unknown>,
    success?: SuccessMessage
  ) => Promise<boolean>
  saveSettings: (patch: SettingsPatch, message?: string) => Promise<boolean>
  confirm: (confirmation: Confirmation) => void
  confirmation: Confirmation | null
  closeConfirmation: () => void
  executeConfirmation: () => void
}
const WorkspaceContext = createContext<Workspace | null>(null)

export function WorkspaceProvider({ children }: { children: ReactNode }) {
  useLanguage()

  const [contentVersion, setContentVersion] = useState(0)
  const contentRefreshPending = useRef(false)
  const [snapshot, setSnapshot] = useState<Snapshot>(previewSnapshot)
  const [loading, setLoading] = useState(true)
  const [ready, setReady] = useState(false)
  const [actionCompletion, setActionCompletion] =
    useState<Workspace["actionCompletion"]>(null)
  const actionSequence = useRef(0)
  const [pending, setPending] = useState(new Set<string>())
  const [feedback, setFeedback] = useState<Workspace["feedback"]>(null)
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null)
  const inFlight = useRef(new Set<string>())
  const mounted = useRef(false)
  const lastSnapshotRequest = useRef(0)
  const feedbackSequence = useRef(0)
  const feedbackContext = useRef("")
  const feedbackEpoch = useRef(0)
  const preferenceSequence = useRef(0)
  const preferenceQueue = useRef<Promise<unknown>>(Promise.resolve())
  const preferenceCount = useRef(0)
  const preferenceWrites = useRef(
    new Map<"theme" | "salutation", { version: number; value: string }>()
  )
  const committedPreferences = useRef({
    theme: previewSnapshot.settings.theme,
    salutation: previewSnapshot.settings.salutation,
  })
  const projectPreferences = useCallback(
    (next: Snapshot): Snapshot => ({
      ...next,
      settings: {
        ...next.settings,
        ...Object.fromEntries(
          [...preferenceWrites.current].map(([key, entry]) => [
            key,
            entry.value,
          ])
        ),
      },
    }),
    []
  )

  const setFeedbackContext = useCallback((context: string) => {
    if (feedbackContext.current === context) return
    feedbackContext.current = context
    feedbackEpoch.current += 1
    setFeedback(null)
  }, [])
  // Fetch backend state. The request number keeps a slow old reply from replacing newer data.
  const refresh = useCallback(
    async (scope = feedbackEpoch.current, contentChanged = true) => {
      const request = ++lastSnapshotRequest.current
      contentRefreshPending.current ||= contentChanged
      try {
        const next = await api.snapshot()
        if (mounted.current && request === lastSnapshotRequest.current) {
          committedPreferences.current = {
            theme: next.settings.theme,
            salutation: next.settings.salutation,
          }
          setLanguage(next.settings.output_language ?? "zh")
          setSnapshot(projectPreferences(next))
          if (contentRefreshPending.current) {
            setContentVersion((version) => version + 1)
            contentRefreshPending.current = false
          }
          setReady(true)
        }
        return true
      } catch (error) {
        if (mounted.current && request === lastSnapshotRequest.current) {
          // A failed refresh may follow a backend lock. Never keep protected content visible.
          setSnapshot(clearRemoteContent)
          setReady(false)
          setConfirmation(null)
          if (scope === feedbackEpoch.current)
            setFeedback({
              id: ++feedbackSequence.current,
              message: t("无法读取本机状态：{0}", [errorText(error)]),
              error: true,
            })
        }
        return false
      } finally {
        if (mounted.current && request === lastSnapshotRequest.current)
          setLoading(false)
      }
    },
    [projectPreferences]
  )
  useEffect(() => {
    mounted.current = true
    let active = true
    let removeListener: (() => void) | undefined
    let invalidateTimer: ReturnType<typeof setTimeout> | undefined
    let contentInvalidated = false
    void api
      .onChanged((change) => {
        if (!active) return
        if (change?.connection_lost) {
          setSnapshot(clearRemoteContent)
          setReady(false)
          void refresh()
          return
        }
        // Coalesce bursts of updates, but keep runtime-only refreshes from invalidating loaded messages.
        contentInvalidated ||= change?.resource !== "runtime"
        if (invalidateTimer === undefined)
          invalidateTimer = setTimeout(() => {
            invalidateTimer = undefined
            const content = contentInvalidated
            contentInvalidated = false
            if (active) void refresh(feedbackEpoch.current, content)
          }, 100)
      })
      .then((unlisten) => {
        if (active) {
          removeListener = unlisten
          void refresh()
        } else unlisten()
      })
      .catch((error) => {
        if (active) {
          void refresh()
          setFeedback({
            id: ++feedbackSequence.current,
            message: t("状态监听未连接：{0}", [errorText(error)]),
            error: true,
          })
        }
      })
    // Polling is a backup in case a backend change event is missed.
    const timer = desktopAvailable()
      ? window.setInterval(() => {
          if (active) void refresh(feedbackEpoch.current, false)
        }, 30000)
      : undefined
    return () => {
      active = false
      mounted.current = false
      removeListener?.()
      window.clearInterval(timer)
      clearTimeout(invalidateTimer)
    }
  }, [refresh])
  const dockVisible =
    ready && snapshot.capabilities?.platform === "macos"
      ? snapshot.settings.show_in_dock
      : undefined
  useEffect(() => {
    if (dockVisible === undefined || !desktopAvailable()) return
    // Tao ignores hide requests for one second after showing the Dock icon.
    const timer = window.setTimeout(
      () => {
        void api.setDockVisibility(dockVisible).catch((error) =>
          setFeedback({
            id: ++feedbackSequence.current,
            message: t("无法更新 Dock 图标：{0}", [errorText(error)]),
            error: true,
          })
        )
      },
      dockVisible ? 0 : 1100
    )
    return () => window.clearTimeout(timer)
  }, [dockVisible])
  useEffect(() => {
    let active = true
    let removeListener: (() => void) | undefined
    void api
      .onQuitFailed((error) => {
        if (active)
          setFeedback({
            id: ++feedbackSequence.current,
            message: t("无法退出 ORIS，请重试：{0}", [errorText(error)]),
            error: true,
          })
      })
      .then((unlisten) => {
        if (active) removeListener = unlisten
        else unlisten()
      })
      .catch(() => {
        // The normal connection feedback still reports an unavailable native bridge.
      })
    return () => {
      active = false
      removeListener?.()
    }
  }, [])
  // Run one named action at a time, show its result, and then reload backend state.
  const perform = useCallback(
    async (
      key: string,
      task: () => Promise<unknown>,
      success?: SuccessMessage
    ) => {
      if (inFlight.current.has(key)) return false
      const scope = feedbackEpoch.current
      // A new explicit action replaces feedback from the previous attempt.
      setFeedback((current) =>
        current?.error && current.operation === key ? current : null
      )
      inFlight.current.add(key)
      setPending(new Set(inFlight.current))
      try {
        const result = await task()
        const refreshed = await refresh(scope)
        if (refreshed && scope === feedbackEpoch.current && mounted.current)
          setActionCompletion({ key, sequence: ++actionSequence.current })
        if (
          success &&
          refreshed &&
          scope === feedbackEpoch.current &&
          mounted.current
        )
          setFeedback({
            id: ++feedbackSequence.current,
            message: typeof success === "function" ? success(result) : success,
            error: false,
            operation: key,
          })
        if (
          !success &&
          refreshed &&
          scope === feedbackEpoch.current &&
          mounted.current
        )
          setFeedback(null)
        return true
      } catch (error) {
        if (desktopAvailable()) void api.reportFailure(key).catch(() => {})
        if (scope === feedbackEpoch.current && mounted.current)
          setFeedback({
            id: ++feedbackSequence.current,
            message: errorText(error),
            error: true,
            operation: key,
          })
        return false
      } finally {
        inFlight.current.delete(key)
        if (mounted.current) setPending(new Set(inFlight.current))
      }
    },
    [refresh]
  )
  const saveSettings = useCallback(
    (patch: SettingsPatch, message?: string): Promise<boolean> => {
      const keys = Object.keys(patch)
      if (
        !keys.length ||
        !keys.every((key) => key === "theme" || key === "salutation")
      )
        return perform("settings", () => api.settings(patch), message)
      // Only presentation preferences are optimistic. Writes are serialized; newest UI intent wins.
      const fields = keys as ("theme" | "salutation")[]
      const version = ++preferenceSequence.current,
        scope = feedbackEpoch.current
      for (const key of fields)
        preferenceWrites.current.set(key, {
          version,
          value: String(patch[key]),
        })
      setSnapshot((current) => projectPreferences(current))
      preferenceCount.current++
      inFlight.current.add("preferences")
      setPending(new Set(inFlight.current))
      const task = preferenceQueue.current.then(async () => {
        let currentIntent = false
        try {
          const saved = await api.settings(patch)
          for (const key of fields) {
            Object.assign(committedPreferences.current, { [key]: saved[key] })
            if (preferenceWrites.current.get(key)?.version === version) {
              preferenceWrites.current.delete(key)
              currentIntent = true
            }
          }
          if (mounted.current)
            setSnapshot((current) =>
              projectPreferences({
                ...current,
                settings: {
                  ...current.settings,
                  ...committedPreferences.current,
                },
              })
            )
          const refreshed = await refresh(scope, false)
          if (
            message &&
            refreshed &&
            currentIntent &&
            version === preferenceSequence.current &&
            scope === feedbackEpoch.current &&
            mounted.current
          )
            setFeedback({
              id: ++feedbackSequence.current,
              message,
              error: false,
              operation: "preferences",
            })
          return true
        } catch (error) {
          for (const key of fields)
            if (preferenceWrites.current.get(key)?.version === version) {
              preferenceWrites.current.delete(key)
              currentIntent = true
            }
          if (mounted.current)
            setSnapshot((current) =>
              projectPreferences({
                ...current,
                settings: {
                  ...current.settings,
                  ...committedPreferences.current,
                },
              })
            )
          if (
            currentIntent &&
            scope === feedbackEpoch.current &&
            mounted.current
          )
            setFeedback({
              id: ++feedbackSequence.current,
              message: t("偏好未保存，已恢复原值：{0}", [errorText(error)]),
              error: true,
              operation: "preferences",
            })
          return false
        } finally {
          preferenceCount.current--
          if (!preferenceCount.current) inFlight.current.delete("preferences")
          if (mounted.current) setPending(new Set(inFlight.current))
        }
      })
      preferenceQueue.current = task
      return task
    },
    [perform, refresh, projectPreferences]
  )
  const value = useMemo<Workspace>(
    () => ({
      snapshot,
      contentVersion,
      loading,
      ready,
      preview: !desktopAvailable(),
      pending,
      actionCompletion,
      feedback,
      refresh,
      dismissFeedback: () => setFeedback(null),
      setFeedbackContext,
      perform,
      saveSettings,
      confirm: setConfirmation,
      confirmation,
      closeConfirmation: () => setConfirmation(null),
      executeConfirmation: () => {
        if (confirmation)
          void perform("confirm", confirmation.onConfirm).then((success) => {
            if (success) setConfirmation(null)
          })
      },
    }),
    [
      snapshot,
      contentVersion,
      loading,
      ready,
      pending,
      actionCompletion,
      feedback,
      refresh,
      setFeedbackContext,
      perform,
      saveSettings,
      confirmation,
    ]
  )
  return (
    <WorkspaceContext.Provider value={value}>
      {children}
      <RefreshNotice
        check={snapshot.refresh}
        sources={snapshot.sources}
        locked={snapshot.history_lock.locked}
        busy={pending.has("check-and-speak")}
        onRetry={() => void perform("check-and-speak", api.checkAndSpeak)}
      />
      {!snapshot.history_lock.locked && (
        <FeedbackToast
          feedback={feedback}
          onDismiss={() => setFeedback(null)}
        />
      )}
    </WorkspaceContext.Provider>
  )
}

// This hook and its provider intentionally share their private context.
// eslint-disable-next-line react-refresh/only-export-components
export function useWorkspace() {
  const context = useContext(WorkspaceContext)
  if (!context) throw new Error("WorkspaceProvider is missing")
  return context
}
