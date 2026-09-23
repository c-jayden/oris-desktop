// @vitest-environment jsdom
import { act, renderHook, waitFor } from "@testing-library/react"
import { expect, it } from "vitest"
import { previewSnapshot, type Snapshot } from "./api"
import { useSetupNavigation } from "./setup-navigation"
const base: Snapshot = {
  ...previewSnapshot,
  onboarding: {
    voice_tested: false,
    mail_tested: {},
    sample_completed: false,
    sample_job_id: null,
  },
}
const verified: Snapshot = {
  ...base,
  onboarding: { ...base.onboarding!, voice_tested: true },
}
const pending = new Set<string>()
it("returns only after the step opened from setup becomes complete", async () => {
  const { result, rerender } = renderHook(
    ({ snapshot }) => useSetupNavigation(snapshot, pending, null, false),
    { initialProps: { snapshot: base } }
  )
  act(() => result.current.startSetup(1))
  expect(result.current.route.page).toBe("settings")
  rerender({ snapshot: verified })
  await waitFor(() => expect(result.current.route.page).toBe("inbox"))
})
it("does not redirect manually opened settings", async () => {
  const { result, rerender } = renderHook(
    ({ snapshot }) => useSetupNavigation(snapshot, pending, null, false),
    { initialProps: { snapshot: base } }
  )
  act(() => result.current.navigate("settings", "voice"))
  rerender({ snapshot: verified })
  await act(async () => {})
  expect(result.current.route.page).toBe("settings")
})
it("cancels auto-return after the user navigates elsewhere", async () => {
  const { result, rerender } = renderHook(
    ({ snapshot }) => useSetupNavigation(snapshot, pending, null, false),
    { initialProps: { snapshot: base } }
  )
  act(() => result.current.startSetup(1))
  act(() => result.current.navigate("connections"))
  rerender({ snapshot: verified })
  await act(async () => {})
  expect(result.current.route.page).toBe("connections")
})
it("waits for a token or editor dialog to close", async () => {
  const { result, rerender } = renderHook(
    ({ snapshot, blocked }) =>
      useSetupNavigation(snapshot, pending, null, blocked),
    { initialProps: { snapshot: base, blocked: false } }
  )
  act(() => result.current.startSetup(1))
  rerender({ snapshot: verified, blocked: true })
  await act(async () => {})
  expect(result.current.route.page).toBe("settings")
  rerender({ snapshot: verified, blocked: false })
  await waitFor(() => expect(result.current.route.page).toBe("inbox"))
})
it("allows revisiting a finished step and waits for a fresh successful test", async () => {
  const first = { key: "test-minimax", sequence: 1 }
  const { result, rerender } = renderHook(
    ({ completion }) =>
      useSetupNavigation(verified, pending, completion, false),
    { initialProps: { completion: first } }
  )
  act(() => result.current.startSetup(1))
  await act(async () => {})
  expect(result.current.route.page).toBe("settings")
  rerender({ completion: { key: "copy", sequence: 2 } })
  await act(async () => {})
  expect(result.current.route.page).toBe("settings")
  rerender({ completion: { key: "test-minimax", sequence: 3 } })
  await waitFor(() => expect(result.current.route.page).toBe("inbox"))
})

it("returns when a revisited step becomes incomplete and is completed again", async () => {
  const { result, rerender } = renderHook(
    ({ snapshot }) => useSetupNavigation(snapshot, pending, null, false),
    { initialProps: { snapshot: verified } }
  )
  act(() => result.current.startSetup(1))
  rerender({ snapshot: base })
  await waitFor(() =>
    expect(result.current.route.setup?.initiallyComplete).toBe(false)
  )
  rerender({ snapshot: verified })
  await waitFor(() => expect(result.current.route.page).toBe("inbox"))
})
