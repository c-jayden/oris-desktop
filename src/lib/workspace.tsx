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
import { FeedbackToast } from "@/components/oris/feedback-toast"
import { errorText } from "@/lib/presentation"
import type { Confirmation } from "@/components/oris/confirm-dialog"

type SuccessMessage = string | ((result: unknown) => string)

interface Workspace {
  snapshot: Snapshot
  loading: boolean
  ready: boolean
  preview: boolean
  actionCompletion: { key: string; sequence: number } | null
  pending: Set<string>
  feedback: { id: number; message: string; error: boolean } | null
  refresh: () => Promise<boolean>
  dismissFeedback: () => void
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
  // Fetch backend state. The request number keeps a slow old reply from replacing newer data.
  const refresh = useCallback(async () => {
    const request = ++lastSnapshotRequest.current
    try {
      const next = await api.snapshot()
      if (mounted.current && request === lastSnapshotRequest.current) {
        setSnapshot(next)
        setReady(true)
      }
      return true
    } catch (error) {
      if (mounted.current && request === lastSnapshotRequest.current) {
        // A failed refresh may follow a backend lock. Never keep protected content visible.
        setSnapshot((current) => current.history_lock.enabled ? {
          ...current,
          history_lock: { ...current.history_lock, locked: true },
          jobs: [], events: [], sources: [], automations: [], automation_runs: [],
          refresh: { running: false, results: {} },
        } : current)
        setReady(false)
        setConfirmation(null)
        setFeedback({
          id: ++feedbackSequence.current,
          message: `无法读取本机状态：${errorText(error)}`,
          error: true,
        })
      }
      return false
    } finally {
      if (mounted.current && request === lastSnapshotRequest.current)
        setLoading(false)
    }
  }, [])
  useEffect(() => {
    mounted.current = true
    let active = true
    queueMicrotask(() => {
      if (active) void refresh()
    })
    let removeListener: (() => void) | undefined
    void api
      .onChanged(() => {
        if (active) void refresh()
      })
      .then((unlisten) => {
        if (active) removeListener = unlisten
        else unlisten()
      })
      .catch((error) => {
        if (active)
          setFeedback({
            id: ++feedbackSequence.current,
            message: `状态监听未连接：${errorText(error)}`,
            error: true,
          })
      })
    // Polling is a backup in case a backend change event is missed.
    const timer = desktopAvailable()
      ? window.setInterval(() => {
          if (active) void refresh()
        }, 5000)
      : undefined
    return () => {
      active = false
      mounted.current = false
      removeListener?.()
      window.clearInterval(timer)
    }
  }, [refresh])
  // Run one named action at a time, show its result, and then reload backend state.
  const perform = useCallback(
    async (
      key: string,
      task: () => Promise<unknown>,
      success?: SuccessMessage
    ) => {
      if (inFlight.current.has(key)) return false
      // A new explicit action replaces feedback from the previous attempt.
      setFeedback(null)
      inFlight.current.add(key)
      setPending(new Set(inFlight.current))
      try {
        const result = await task()
        const refreshed = await refresh()
        if (refreshed)
          setActionCompletion({ key, sequence: ++actionSequence.current })
        if (success && refreshed)
          setFeedback({
            id: ++feedbackSequence.current,
            message: typeof success === "function" ? success(result) : success,
            error: false,
          })
        return true
      } catch (error) {
        setFeedback({
          id: ++feedbackSequence.current,
          message: errorText(error),
          error: true,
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
    (patch: SettingsPatch, message?: string) =>
      perform("settings", () => api.settings(patch), message),
    [perform]
  )
  const value = useMemo<Workspace>(
    () => ({
      snapshot,
      loading,
      ready,
      preview: !desktopAvailable(),
      pending,
      actionCompletion,
      feedback,
      refresh,
      dismissFeedback: () => setFeedback(null),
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
      loading,
      ready,
      pending,
      actionCompletion,
      feedback,
      refresh,
      perform,
      saveSettings,
      confirmation,
    ]
  )
  return (
    <WorkspaceContext.Provider value={value}>
      {children}
      {!snapshot.history_lock.locked && (
        <FeedbackToast feedback={feedback} onDismiss={() => setFeedback(null)} />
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
