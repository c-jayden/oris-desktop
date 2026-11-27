// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import { act, cleanup, render } from "@testing-library/react"
import { api } from "./api"
import { PermissionsProvider, usePermissions } from "./permissions"
vi.mock("./api", async (original) => {
  const actual = await original<typeof import("./api")>()
  return {
    ...actual,
    desktopAvailable: () => true,
    api: {
      ...actual.api,
      permissions: vi.fn().mockResolvedValue({
        camera: "denied",
        accessibility: false,
        input_monitoring: false,
        full_disk_access: "denied",
        full_disk_detail: "fixture",
      }),
      recheckNotifications: vi.fn().mockResolvedValue(undefined),
      recheckSms: vi.fn().mockResolvedValue(undefined),
      presence: vi.fn(),
    },
  }
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.clearAllMocks()
})
it("refreshes on startup and foreground with deduplication and no permission requests", async () => {
  vi.useFakeTimers()
  render(
    <PermissionsProvider>
      <span>fixture</span>
    </PermissionsProvider>
  )
  await act(async () => {
    await Promise.resolve()
  })
  expect(api.permissions).toHaveBeenCalledTimes(1)
  await act(async () => {
    window.dispatchEvent(new Event("focus"))
    window.dispatchEvent(new Event("focus"))
  })
  expect(api.permissions).toHaveBeenCalledTimes(1)
  await act(async () => {
    await vi.advanceTimersByTimeAsync(2000)
  })
  expect(api.permissions).toHaveBeenCalledTimes(2)
  expect(api.recheckNotifications).toHaveBeenCalledTimes(2)
  expect(api.recheckSms).toHaveBeenCalledTimes(2)
  expect(api.presence).not.toHaveBeenCalled()
  cleanup()
  await act(async () => {
    await vi.advanceTimersByTimeAsync(60000)
  })
  expect(api.permissions).toHaveBeenCalledTimes(2)
})

it("bypasses the 2s cooldown on explicit refresh", async () => {
  vi.useFakeTimers()
  let refreshFn: (() => Promise<boolean>) | null = null
  function Probe() {
    const { refresh } = usePermissions()
    refreshFn = refresh
    return null
  }
  render(
    <PermissionsProvider>
      <Probe />
    </PermissionsProvider>
  )
  await act(async () => {
    await Promise.resolve()
  })
  expect(api.permissions).toHaveBeenCalledTimes(1)
  await act(async () => {
    await refreshFn?.()
  })
  expect(api.permissions).toHaveBeenCalledTimes(2)
})
