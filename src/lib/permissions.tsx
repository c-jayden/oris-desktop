import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Read system permissions for optional feature setup and diagnostics.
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
  type PermissionReport,
  type PresenceAction,
} from "@/lib/api"
import { errorText } from "@/lib/presentation"

import { allPermissionsGranted } from "@/lib/permission-status"

interface PermissionsState {
  report: PermissionReport | null
  checking: boolean
  refreshing: boolean
  entering: boolean
  checked: boolean
  preview: boolean
  accepted: boolean
  allGranted: boolean
  error: string | null
  pendingAction: PresenceAction | null
  refresh: () => Promise<boolean>
  request: (action: PresenceAction) => Promise<void>
  enter: () => Promise<void>
}
const PermissionsContext = createContext<PermissionsState | null>(null)

export function PermissionsProvider({ children }: { children: ReactNode }) {
  useLanguage()

  const preview = !desktopAvailable()
  const [report, setReport] = useState<PermissionReport | null>(null)
  const [checking, setChecking] = useState(!preview)
  const [refreshing, setRefreshing] = useState(false)
  const [entering, setEntering] = useState(false)
  const [checked, setChecked] = useState(false)
  const [accepted, setAccepted] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [pendingAction, setPendingAction] = useState<PresenceAction | null>(
    null
  )
  const mounted = useRef(false)
  const initialCheck = useRef(true)
  const inFlight = useRef<Promise<boolean> | null>(null)
  const lastCheck = useRef(0)
  const lastGranted = useRef(false)
  const trailing = useRef<ReturnType<typeof setTimeout> | null>(null)
  const checkAgain = useRef<() => Promise<boolean>>(() =>
    Promise.resolve(false)
  )
  // Share one active permission request so refresh events cannot return out of order.
  const checkPermissions = useCallback(
    (force = false): Promise<boolean> => {
      if (preview) return Promise.resolve(false)
      if (inFlight.current) return inFlight.current
      if (force) {
        if (trailing.current) {
          clearTimeout(trailing.current)
          trailing.current = null
        }
      } else {
        const remaining = 2000 - (Date.now() - lastCheck.current)
        if (remaining > 0) {
          if (!trailing.current)
            trailing.current = setTimeout(() => {
              trailing.current = null
              if (mounted.current) void checkAgain.current()
            }, remaining)
          return Promise.resolve(lastGranted.current)
        }
      }
      lastCheck.current = Date.now()
      if (mounted.current) setChecking(true)
      const task = (async () => {
        try {
          const [next] = await Promise.all([
            api.permissions(),
            Promise.allSettled([api.recheckNotifications(), api.recheckSms()]),
          ])
          if (!mounted.current) return false
          const granted = allPermissionsGranted(next)
          lastGranted.current = granted
          setReport(next)
          setError(null)
          // Already-granted permissions may pass at startup. A missing permission closes the gate.
          if (initialCheck.current || !granted)
            setAccepted(granted && initialCheck.current)
          initialCheck.current = false
          return granted
        } catch (failure) {
          if (mounted.current) {
            // A failed check must not leave an old approved result on screen.
            setReport(null)
            setAccepted(false)
            setError(t("无法读取系统授权状态：{0}", [errorText(failure)]))
          }
          initialCheck.current = false
          return false
        } finally {
          inFlight.current = null
          if (mounted.current) {
            setChecking(false)
            setChecked(true)
          }
        }
      })()
      inFlight.current = task
      return task
    },
    [preview]
  )
  useEffect(() => {
    checkAgain.current = checkPermissions
  }, [checkPermissions])
  useEffect(() => {
    mounted.current = true
    let active = true
    const check = () => {
      if (active) void checkPermissions()
    }
    const visible = () => {
      if (document.visibilityState === "visible") check()
    }
    queueMicrotask(check)
    window.addEventListener("focus", check)
    document.addEventListener("visibilitychange", visible)
    const timer = preview
      ? undefined
      : window.setInterval(() => {
          if (document.visibilityState === "visible") check()
        }, 60000)
    return () => {
      active = false
      mounted.current = false
      window.removeEventListener("focus", check)
      document.removeEventListener("visibilitychange", visible)
      window.clearInterval(timer)
      if (trailing.current) {
        clearTimeout(trailing.current)
        trailing.current = null
      }
    }
  }, [preview, checkPermissions])
  // Only a manual refresh controls the refresh button's loading state.
  const refresh = useCallback(async () => {
    if (preview) return false
    setRefreshing(true)
    try {
      return await checkPermissions(true)
    } finally {
      if (mounted.current) setRefreshing(false)
    }
  }, [preview, checkPermissions])
  // Ask for a permission only after the user clicks its button.
  const request = useCallback(
    async (action: PresenceAction) => {
      if (preview || pendingAction) return
      setPendingAction(action)
      setError(null)
      try {
        await api.presence(action)
        // Register the app first, then open the right pane from the same button.
        if (action === "request_accessibility")
          await api.presence("open_accessibility_settings")
        if (action === "request_input_monitoring")
          await api.presence("open_input_monitoring_settings")
        await checkPermissions(true)
      } catch (failure) {
        if (mounted.current) setError(errorText(failure))
      } finally {
        if (mounted.current) setPendingAction(null)
      }
    },
    [preview, pendingAction, checkPermissions]
  )
  // Check again before opening the workspace; an old green badge is not enough.
  const enter = useCallback(async () => {
    if (preview) return
    setEntering(true)
    try {
      const granted = await checkPermissions(true)
      if (mounted.current) setAccepted(granted)
    } finally {
      if (mounted.current) setEntering(false)
    }
  }, [preview, checkPermissions])
  const value = useMemo<PermissionsState>(
    () => ({
      report,
      checking,
      refreshing,
      entering,
      checked,
      preview,
      accepted,
      allGranted: !preview && allPermissionsGranted(report),
      error,
      pendingAction,
      refresh,
      request,
      enter,
    }),
    [
      report,
      checking,
      refreshing,
      entering,
      checked,
      preview,
      accepted,
      error,
      pendingAction,
      refresh,
      request,
      enter,
    ]
  )
  return (
    <PermissionsContext.Provider value={value}>
      {children}
    </PermissionsContext.Provider>
  )
}

// eslint-disable-next-line react-refresh/only-export-components
export function usePermissions() {
  const value = useContext(PermissionsContext)
  if (!value) throw new Error("PermissionsProvider is missing")
  return value
}
