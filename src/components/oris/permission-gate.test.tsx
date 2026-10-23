// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, desktopAvailable } from "@/lib/api"
import { PermissionsProvider } from "@/lib/permissions"
import { PermissionList } from "./permission-gate"

vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: vi.fn(),
    api: {
      ...actual.api,
      permissions: vi.fn(),
      presence: vi.fn().mockResolvedValue(undefined),
    },
  }
})
beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(desktopAvailable).mockReturnValue(true)
  vi.mocked(api.permissions).mockResolvedValue({
    camera: "not_determined",
    accessibility: false,
    input_monitoring: false,
    full_disk_access: "unknown",
    full_disk_detail: "通知读取尚未授权",
  })
})
afterEach(cleanup)

it("shows optional permission controls alongside the usable workspace", async () => {
  render(
    <PermissionsProvider>
      <button>打开消息</button>
      <PermissionList />
    </PermissionsProvider>
  )
  expect(screen.getByRole("button", { name: "打开消息" })).toBeEnabled()
  expect(
    await screen.findByRole("button", { name: "授权摄像头" })
  ).toBeEnabled()
  expect(api.presence).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "授权摄像头" }))
  expect(api.presence).toHaveBeenCalledWith("request_camera")
})

it("hides macOS-specific permission instructions on Windows", async () => {
  render(
    <PermissionsProvider>
      <PermissionList platform="windows" />
    </PermissionsProvider>
  )
  expect(await screen.findByText("摄像头")).toBeVisible()
  expect(screen.queryByText("完全磁盘访问")).toBeNull()
  expect(screen.queryByText("辅助功能")).toBeNull()
  expect(screen.queryByText("输入监控")).toBeNull()
})
