import { describe, expect, it } from "vitest"
import { previewSnapshot, type Snapshot, type Source } from "./api"
import { setupSteps, sourceReady } from "./onboarding"
const base: Snapshot = {
  ...previewSnapshot,
  onboarding: {
    voice_tested: false,
    mail_tested: {},
    sample_completed: false,
    sample_job_id: null,
  },
}
const source = (kind: Source["kind"]): Source => ({
  id: "a",
  name: "App",
  kind,
  enabled: true,
  sensitivity: "private",
  summary_enabled: false,
  token_hint: "1234",
  config: { bundle_id: "com.test.app", password_configured: true },
  created_at: 0,
})
describe("setup readiness", () => {
  it("does not treat a saved voice key as a connection test", () =>
    expect(
      setupSteps({
        ...base,
        secret_status: { minimax: true, summary: false },
      })[1].completed
    ).toBe(false))
  it("requires both notification capture and a selected app", () => {
    expect(sourceReady(base, source("notification"))).toBe(false)
    const ready = {
      ...base,
      settings: { ...base.settings, notifications_enabled: true },
      diagnostics: {
        ...base.diagnostics,
        notification_access: { available: true },
      },
    }
    expect(sourceReady(ready, source("notification"))).toBe(true)
    expect(sourceReady(ready, { ...source("notification"), config: {} })).toBe(
      false
    )
  })
  it("requires an actual mail test and a credential", () => {
    expect(sourceReady(base, source("mail"))).toBe(false)
    const ready = {
      ...base,
      onboarding: { ...base.onboarding!, mail_tested: { a: true } },
    }
    expect(sourceReady(ready, source("mail"))).toBe(true)
    expect(
      sourceReady(ready, {
        ...source("mail"),
        config: { password_configured: false },
      })
    ).toBe(false)
  })
  it("requires a running API and an enabled token source", () => {
    expect(sourceReady(base, source("webhook"))).toBe(false)
    const ready = {
      ...base,
      diagnostics: { ...base.diagnostics, api_running: true },
    }
    expect(sourceReady(ready, source("webhook"))).toBe(true)
    expect(sourceReady(ready, { ...source("webhook"), enabled: false })).toBe(
      false
    )
  })
  it("retains audition completion after history is cleared", () => {
    expect(
      setupSteps({
        ...base,
        jobs: [],
        onboarding: { ...base.onboarding!, sample_completed: true },
      })[3].completed
    ).toBe(true)
  })
})

it("puts identity first without changing the meaning of completed steps", () => {
  const steps = setupSteps({
    ...base,
    settings: { ...base.settings, presence_enabled: true },
    presence: { ...base.presence, enrolled: true },
    onboarding: {
      ...base.onboarding!,
      voice_tested: true,
      sample_completed: true,
    },
  })
  expect(steps.map((step) => step.id)).toEqual([
    "identity",
    "voice",
    "sources",
    "sample",
  ])
  expect(steps.map((step) => step.completed)).toEqual([true, true, false, true])
})
