// Only a route opened from a setup step may automatically return to setup.
import { useEffect, useState } from "react"
import type { Snapshot } from "./api"
import { setupSteps } from "./onboarding"
type Completion = { key: string; sequence: number } | null
interface SetupVisit {
  stepId: string
  initiallyComplete: boolean
  sequence: number
  sampleJobId: string | null
}
interface Route {
  page: string
  section: string
  key: number
  setup?: SetupVisit
}
export function shouldReturnToSetup(
  visit: SetupVisit,
  snapshot: Snapshot,
  action: Completion
): boolean {
  const complete = setupSteps(snapshot).find(
    (step) => step.id === visit.stepId
  )?.completed
  if (!complete) return false
  if (!visit.initiallyComplete) return true
  // Revisiting a finished step must not bounce back before the user does anything.
  if (visit.stepId === "sample")
    return Boolean(
      snapshot.onboarding?.sample_job_id &&
      snapshot.onboarding.sample_job_id !== visit.sampleJobId &&
      snapshot.jobs.some(
        (job) =>
          job.id === snapshot.onboarding?.sample_job_id &&
          job.status === "completed"
      )
    )
  if (!action || action.sequence <= visit.sequence) return false
  if (visit.stepId === "mode")
    return action.key === "settings" || action.key.startsWith("presence:")
  if (visit.stepId === "voice")
    return action.key === "test-minimax" || action.key === "voice-save"
  if (visit.stepId === "sources")
    return (
      action.key === "source-save" ||
      action.key.startsWith("test:") ||
      action.key.startsWith("source:")
    )
  return [
    "presence:enroll",
    "presence:enroll_add",
    "presence:verify",
    "presence:unlock_identity",
  ].includes(action.key)
}
export function useSetupNavigation(
  snapshot: Snapshot,
  pending: Set<string>,
  actionCompletion: Completion,
  blocked: boolean
) {
  const [route, setRoute] = useState<Route>(() => {
    let page = "inbox"
    try {
      if (sessionStorage.getItem("oris-guide-open") === "1") page = "guide"
    } catch {
      /* Optional. */
    }
    return { page, section: "voice", key: 0 }
  })
  const navigate = (
    page: string,
    section = page === "settings" ? "general" : "voice"
  ) => {
    try {
      if (page === "guide") sessionStorage.setItem("oris-guide-open", "1")
      else {
        sessionStorage.removeItem("oris-guide-open")
        sessionStorage.removeItem("oris-guide-step")
      }
    } catch {
      /* Optional. */
    }
    setRoute((current) => ({ page, section, key: current.key + 1 }))
  }
  const startSetup = (index: number) => {
    const step = setupSteps(snapshot)[index]
    if (!step) return
    setRoute((current) => ({
      page: step.page,
      section: step.section,
      key: current.key + 1,
      setup: {
        stepId: step.id,
        initiallyComplete: step.completed,
        sequence: actionCompletion?.sequence ?? 0,
        sampleJobId: snapshot.onboarding?.sample_job_id ?? null,
      },
    }))
  }
  useEffect(() => {
    if (
      route.setup?.initiallyComplete &&
      !setupSteps(snapshot).find((step) => step.id === route.setup?.stepId)
        ?.completed
    ) {
      let active = true
      queueMicrotask(() => {
        if (active)
          setRoute((current) =>
            current === route && current.setup
              ? {
                  ...current,
                  setup: { ...current.setup, initiallyComplete: false },
                }
              : current
          )
      })
      return () => {
        active = false
      }
    }
    if (
      !route.setup ||
      blocked ||
      pending.size ||
      !shouldReturnToSetup(route.setup, snapshot, actionCompletion)
    )
      return
    let active = true
    // Let the editor close or reveal its one-time token before leaving the page.
    queueMicrotask(() => {
      if (active)
        setRoute((current) =>
          current === route
            ? { page: "inbox", section: "voice", key: current.key + 1 }
            : current
        )
    })
    return () => {
      active = false
    }
  }, [route, snapshot, pending, actionCompletion, blocked])
  const cancelSetup = () =>
    setRoute((current) =>
      current.setup ? { ...current, setup: undefined } : current
    )
  return { route, navigate, startSetup, cancelSetup }
}
