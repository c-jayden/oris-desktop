import { useEffect } from "react"

// Poll on an interval only while the page is visible, with optional refresh on focus/visibility.
export function useVisiblePoll(
  callback: () => void,
  intervalMs: number,
  enabled = true,
  refreshOnVisible = false
) {
  useEffect(() => {
    if (!enabled) return
    const onVisible = () => {
      if (document.visibilityState === "visible") callback()
    }
    if (refreshOnVisible) {
      document.addEventListener("visibilitychange", onVisible)
    }
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") callback()
    }, intervalMs)
    return () => {
      if (refreshOnVisible) {
        document.removeEventListener("visibilitychange", onVisible)
      }
      window.clearInterval(timer)
    }
  }, [callback, intervalMs, enabled, refreshOnVisible])
}
