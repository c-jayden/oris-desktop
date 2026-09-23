// Regression checks for this UI module. Mock data keeps these tests separate from real services.
// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, desktopAvailable, type PermissionReport } from "@/lib/api"
import { PermissionsProvider } from "@/lib/permissions"
import { PermissionGate } from "./permission-gate"

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>()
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
const granted: PermissionReport = {
  camera: "authorized",
  accessibility: true,
  input_monitoring: true,
  full_disk_access: "authorized",
  full_disk_detail: "通知数据库可只读访问",
}
const blocked: PermissionReport = {
  camera: "not_determined",
  accessibility: false,
  input_monitoring: false,
  full_disk_access: "unknown",
  full_disk_detail: "尚未找到可用于核验的通知数据库",
}
const mount = () =>
  render(
    <PermissionsProvider>
      <PermissionGate>
        <button>真实应用操作</button>
      </PermissionGate>
    </PermissionsProvider>
  )

beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(desktopAvailable).mockReturnValue(true)
  vi.mocked(api.permissions).mockResolvedValue(blocked)
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})

describe("application-wide permission onboarding", () => {
  it("reports effective listening access without claiming a separate input grant", async () => {
    vi.mocked(api.permissions).mockResolvedValue({
      ...blocked,
      accessibility: true,
      input_monitoring: true,
    })
    mount()
    expect(await screen.findByLabelText("输入监控已就绪")).toBeVisible()
    expect(screen.getByLabelText("辅助功能已授权")).toBeVisible()
    expect(screen.queryByLabelText("输入监控已授权")).not.toBeInTheDocument()
    expect(
      screen.queryByRole("button", { name: "授权输入监控" })
    ).not.toBeInTheDocument()
    expect(screen.getByText(/辅助功能已覆盖键鼠监听/)).toBeVisible()
    expect(api.presence).not.toHaveBeenCalled()
  })

  it("keeps polling silent and shows loading only for a manual refresh", async () => {
    vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] })
    mount()
    await screen.findByText("尚未找到可用于核验的通知数据库")
    let finish!: (value: PermissionReport) => void
    vi.mocked(api.permissions).mockImplementationOnce(
      () =>
        new Promise<PermissionReport>((resolve) => {
          finish = resolve
        })
    )
    await act(async () => {
      vi.advanceTimersByTime(5000)
    })
    const refresh = screen.getByRole("button", { name: "刷新状态" })
    expect(api.permissions).toHaveBeenCalledTimes(2)
    expect(refresh).toBeEnabled()
    expect(refresh.querySelector(".animate-spin")).toBeNull()
    fireEvent.click(refresh)
    expect(refresh).toBeDisabled()
    expect(refresh.querySelector(".animate-spin")).not.toBeNull()
    // A manual click can share the in-flight poll without starting another request.
    expect(api.permissions).toHaveBeenCalledTimes(2)
    await act(async () => {
      finish(blocked)
    })
    expect(refresh).toBeEnabled()
    expect(refresh.querySelector(".animate-spin")).toBeNull()
  })
  it("shows permission help inline and offers one authorization button per row", async () => {
    mount()
    expect(
      await screen.findByText("尚未找到可用于核验的通知数据库")
    ).toBeVisible()
    expect(screen.getAllByRole("button", { name: /^授权/ })).toHaveLength(4)
    expect(
      screen.queryByRole("button", { name: /^打开.*系统设置/ })
    ).not.toBeInTheDocument()
    expect(screen.queryByText("尚未授权")).not.toBeInTheDocument()
    expect(screen.getAllByText("未授权")).toHaveLength(3)
    fireEvent.click(screen.getByRole("button", { name: "授权输入监控" }))
    await waitFor(() =>
      expect(api.presence).toHaveBeenCalledWith(
        "open_input_monitoring_settings"
      )
    )
    expect(api.presence).toHaveBeenCalledWith("request_input_monitoring")
  })

  it("does not mount application controls or request permission automatically", async () => {
    mount()
    await screen.findByText("尚未找到可用于核验的通知数据库")
    expect(
      screen.queryByRole("button", { name: "真实应用操作" })
    ).not.toBeInTheDocument()
    expect(screen.getByRole("button", { name: "进入 ORIS" })).toBeDisabled()
    expect(screen.queryByText("跳过")).not.toBeInTheDocument()
    expect(api.presence).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole("button", { name: "授权摄像头" }))
    await waitFor(() =>
      expect(api.presence).toHaveBeenCalledWith("request_camera")
    )
  })
  it("requires confirmation after grants, and gates the whole app again after revocation", async () => {
    mount()
    await screen.findByText("尚未找到可用于核验的通知数据库")
    vi.mocked(api.permissions).mockResolvedValue(granted)
    fireEvent.focus(window)
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "进入 ORIS" })).toBeEnabled()
    )
    expect(
      screen.queryByRole("button", { name: "真实应用操作" })
    ).not.toBeInTheDocument()
    fireEvent.click(screen.getByRole("button", { name: "进入 ORIS" }))
    expect(
      await screen.findByRole("button", { name: "真实应用操作" })
    ).toBeInTheDocument()
    vi.mocked(api.permissions).mockResolvedValue({
      ...granted,
      input_monitoring: false,
    })
    fireEvent.focus(window)
    expect(
      await screen.findByRole("button", { name: "授权输入监控" })
    ).toBeInTheDocument()
    expect(
      screen.queryByRole("button", { name: "真实应用操作" })
    ).not.toBeInTheDocument()
  })
  it("does not require AI credentials when permissions were already granted", async () => {
    vi.mocked(api.permissions).mockResolvedValue(granted)
    mount()
    expect(
      await screen.findByRole("button", { name: "真实应用操作" })
    ).toBeInTheDocument()
  })
  it("cannot grant or enter from browser preview", () => {
    vi.mocked(desktopAvailable).mockReturnValue(false)
    mount()
    expect(screen.getByText(/当前是浏览器界面预览/)).toBeInTheDocument()
    expect(screen.getByRole("button", { name: "进入 ORIS" })).toBeDisabled()
    expect(screen.getByRole("button", { name: "授权摄像头" })).toBeDisabled()
    expect(api.permissions).not.toHaveBeenCalled()
    expect(api.presence).not.toHaveBeenCalled()
  })
})
