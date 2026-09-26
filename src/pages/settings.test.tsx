// @vitest-environment jsdom
import { beforeEach, afterEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Snapshot } from "@/lib/api"
import { WorkspaceProvider } from "@/lib/workspace"
import { SettingsPage } from "./settings"
let cameraPermission = "authorized"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: () => false,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      settings: vi.fn().mockResolvedValue(actual.previewSnapshot.settings),
      onChanged: vi.fn().mockResolvedValue(() => {}),
      cameraDevices: vi.fn().mockResolvedValue([]),
      outputDevices: vi.fn().mockResolvedValue([]),
      authorizeSecret: vi.fn().mockResolvedValue(undefined),
      presence: vi.fn().mockResolvedValue({ samples: 1 }),
    },
  }
})
vi.mock("@/lib/permissions", () => ({
  usePermissions: () => ({
    report: { camera: cameraPermission },
    pendingAction: null,
  }),
}))
vi.mock("@/components/theme-provider", () => ({
  useTheme: () => ({ theme: "system", setTheme: vi.fn() }),
}))
let snapshot: Snapshot
beforeEach(() => {
  cameraPermission = "authorized"
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  snapshot = {
    ...previewSnapshot,
    secret_origins: { minimax: "unavailable", summary: "missing" },
    presence: {
      ...previewSnapshot.presence,
      identity_storage_error: "access denied",
    },
  }
  vi.mocked(api.snapshot).mockImplementation(async () => snapshot)
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})
it("allows explicit Windows camera access when permission has not been determined", async () => {
  cameraPermission = "unknown"
  snapshot = {
    ...snapshot,
    settings: { ...snapshot.settings, camera_assist_enabled: true },
    capabilities: { platform: "windows", camera_assist: true },
    presence: { ...snapshot.presence, enrolled: false, identity_storage_error: null },
  }
  vi.mocked(api.cameraDevices).mockResolvedValue([{ id: "usb", name: "USB camera", is_default: true }])
  render(<WorkspaceProvider><SettingsPage initialSection="presence" /></WorkspaceProvider>)
  expect(await screen.findByRole("button", { name: "录入本人身份" })).toBeEnabled()
  await waitFor(() => expect(screen.getByRole("button", { name: "测试摄像头" })).toBeEnabled())
  expect(screen.queryByRole("button", { name: "允许使用摄像头" })).toBeNull()
})
it("offers credential recovery without asking for the old API key again", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="voice" />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "恢复系统凭据库访问" }))
  await waitFor(() =>
    expect(api.authorizeSecret).toHaveBeenCalledWith("minimax")
  )
})
it("does not present an inaccessible identity profile as missing", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="presence" />
    </WorkspaceProvider>
  )
  expect(await screen.findByText("身份档案暂不可读")).toBeInTheDocument()
  expect(
    screen.queryByRole("button", { name: "录入本人身份" })
  ).not.toBeInTheDocument()
  fireEvent.click(screen.getByRole("button", { name: "恢复身份档案访问" }))
  await waitFor(() =>
    expect(api.presence).toHaveBeenCalledWith("unlock_identity")
  )
})
it("keeps default voice identifiers out of the main form", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="voice" />
    </WorkspaceProvider>
  )
  expect(await screen.findByLabelText("音色")).toHaveTextContent("温润男声")
  expect(screen.queryByLabelText("音色 ID")).not.toBeInTheDocument()
  expect(screen.getByLabelText("服务地址")).not.toBeVisible()
})

it("starts with general settings and saves an empty salutation", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage />
    </WorkspaceProvider>
  )
  expect(
    await screen.findByRole("heading", { name: "通用设置" })
  ).toBeInTheDocument()
  const field = screen.getByLabelText("称呼")
  expect(field).toHaveValue("先生")
  fireEvent.change(field, { target: { value: "" } })
  fireEvent.click(screen.getByRole("button", { name: "保存称呼" }))
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ salutation: "" })
  )
})

it("saves Dock visibility independently of login startup", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage />
    </WorkspaceProvider>
  )
  const toggle = await screen.findByRole("switch", { name: "在 Dock 中显示" })
  expect(toggle).toBeChecked()
  fireEvent.click(toggle)
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ show_in_dock: false })
  )
})
