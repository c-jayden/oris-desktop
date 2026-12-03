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
import {
  api,
  desktopAvailable,
  previewSnapshot,
  type Snapshot,
} from "@/lib/api"
import { WorkspaceProvider } from "@/lib/workspace"
import { SettingsPage } from "./settings"
let cameraPermission = "authorized"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: vi.fn(() => false),
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      settings: vi.fn().mockResolvedValue(actual.previewSnapshot.settings),
      setDockVisibility: vi.fn().mockResolvedValue(undefined),
      onChanged: vi.fn().mockResolvedValue(() => {}),
      cameraDevices: vi.fn().mockResolvedValue([]),
      outputDevices: vi.fn().mockResolvedValue([]),
      authorizeSecret: vi.fn().mockResolvedValue(undefined),
      secret: vi.fn().mockResolvedValue(undefined),
      removeSecret: vi.fn().mockResolvedValue(undefined),
      presence: vi.fn().mockResolvedValue({ samples: 1 }),
      verifyIdentity: vi.fn(),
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
  vi.mocked(desktopAvailable).mockReturnValue(false)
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
    presence: {
      ...snapshot.presence,
      enrolled: false,
      identity_storage_error: null,
    },
  }
  vi.mocked(api.cameraDevices).mockResolvedValue([
    { id: "usb", name: "USB camera", is_default: true },
  ])
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="presence" />
    </WorkspaceProvider>
  )
  expect(
    await screen.findByRole("button", { name: "录入本人身份" })
  ).toBeEnabled()
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "测试摄像头" })).toBeEnabled()
  )
  expect(screen.queryByRole("button", { name: "允许使用摄像头" })).toBeNull()
})
it("offers credential recovery without asking for the old API key again", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="voice" />
    </WorkspaceProvider>
  )
  fireEvent.click(
    await screen.findByRole("button", { name: "恢复系统凭据库访问" })
  )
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
  expect(screen.queryByLabelText("请求地址")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "声音参数" }))
  expect(await screen.findByLabelText("请求地址")).toBeVisible()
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

it("applies the saved macOS Dock preference on startup and after toggling it", async () => {
  vi.mocked(desktopAvailable).mockReturnValue(true)
  snapshot.capabilities = { platform: "macos" }
  snapshot.settings = { ...snapshot.settings, show_in_dock: false }
  vi.mocked(api.settings).mockImplementationOnce(async () => {
    snapshot.settings = { ...snapshot.settings, show_in_dock: true }
    return snapshot.settings
  })
  render(
    <WorkspaceProvider>
      <SettingsPage />
    </WorkspaceProvider>
  )
  const dock = await screen.findByRole("switch", { name: "在 Dock 中显示" })
  expect(dock).not.toBeChecked()
  await waitFor(
    () => expect(api.setDockVisibility).toHaveBeenCalledWith(false),
    {
      timeout: 2500,
    }
  )
  fireEvent.click(dock)
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ show_in_dock: true })
  )
  await waitFor(() =>
    expect(api.setDockVisibility).toHaveBeenLastCalledWith(true)
  )
  expect(dock).toBeChecked()
})

it("keeps the macOS Dock preference off the Windows settings page", async () => {
  snapshot.capabilities = { platform: "windows" }
  render(
    <WorkspaceProvider>
      <SettingsPage />
    </WorkspaceProvider>
  )
  expect(await screen.findByRole("heading", { name: "通用设置" })).toBeVisible()
  expect(screen.queryByRole("switch", { name: "在 Dock 中显示" })).toBeNull()
  expect(screen.getByRole("switch", { name: "登录时启动" })).toBeVisible()
})

it("keeps external requests out of general settings and lists shortcuts separately", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage />
    </WorkspaceProvider>
  )
  expect(await screen.findByLabelText("称呼")).toBeVisible()
  expect(screen.queryByLabelText("端口")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "快捷键" }))
  expect(
    await screen.findByRole("heading", { name: "全局快捷键" })
  ).toBeVisible()
})
it("saves a valid idle threshold immediately without a save button", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="presence" />
    </WorkspaceProvider>
  )
  const input = await screen.findByLabelText("空闲多久后视为离开（秒）")
  expect(screen.queryByRole("button", { name: "保存离开判断时间" })).toBeNull()
  fireEvent.change(input, { target: { value: "300" } })
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ idle_seconds: 300 })
  )
  fireEvent.change(input, { target: { value: "3" } })
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(1))
})

it("discards manual-save drafts on category changes and page remounts", async () => {
  const view = render(
    <WorkspaceProvider>
      <SettingsPage />
    </WorkspaceProvider>
  )
  fireEvent.change(await screen.findByLabelText("称呼"), {
    target: { value: "Unsaved name" },
  })
  fireEvent.click(screen.getByRole("button", { name: "AI 摘要" }))
  const model = screen.getByLabelText("模型")
  const savedModel = snapshot.settings.summary.model
  fireEvent.change(model, { target: { value: "unsaved-model" } })
  fireEvent.click(screen.getByRole("button", { name: "通用" }))
  expect(screen.getByLabelText("称呼")).toHaveValue(
    snapshot.settings.salutation
  )
  fireEvent.click(screen.getByRole("button", { name: "AI 摘要" }))
  expect(screen.getByLabelText("模型")).toHaveValue(savedModel)
  fireEvent.click(screen.getByRole("button", { name: "打扰规则" }))
  fireEvent.change(screen.getByLabelText("勿扰开始"), {
    target: { value: "18:00" },
  })
  fireEvent.change(screen.getByLabelText("普通消息合并等待（秒）"), {
    target: { value: "25" },
  })
  fireEvent.click(screen.getByRole("button", { name: "通用" }))
  fireEvent.click(screen.getByRole("button", { name: "打扰规则" }))
  expect(screen.getByLabelText("勿扰开始")).toHaveValue(
    snapshot.settings.quiet_start
  )
  expect(screen.getByLabelText("普通消息合并等待（秒）")).toHaveValue(
    snapshot.settings.merge_window_seconds
  )
  expect(api.settings).not.toHaveBeenCalled()
  view.unmount()
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="summary" />
    </WorkspaceProvider>
  )
  expect(await screen.findByLabelText("模型")).toHaveValue(savedModel)
})

it("opens the audition editor from the guide without queuing speech", async () => {
  const sample = vi.spyOn(api, "sample")
  try {
    render(
      <WorkspaceProvider>
        <SettingsPage initialSection="voice" guideStep="sample" />
      </WorkspaceProvider>
    )
    expect(
      await screen.findByRole("dialog", { name: "试听一句话" })
    ).toBeVisible()
    expect(sample).not.toHaveBeenCalled()
  } finally {
    sample.mockRestore()
  }
})

it("reopens the guide without resetting first-run completion", async () => {
  const openGuide = vi.fn()
  render(
    <WorkspaceProvider>
      <SettingsPage onOpenGuide={openGuide} />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "打开配置引导" }))
  await waitFor(() => expect(openGuide).toHaveBeenCalledOnce())
  expect(api.settings).not.toHaveBeenCalled()
})

it("does not present a superseded camera match as current presence", async () => {
  snapshot.settings = { ...snapshot.settings, camera_assist_enabled: true }
  snapshot.presence = {
    ...snapshot.presence,
    state: "unknown",
    identity_valid: true,
    enrolled: true,
    identity_storage_error: null,
  }
  vi.mocked(api.verifyIdentity).mockResolvedValue({
    applied: false,
    outcome: "owner",
    detail: "",
    enrolled: true,
    elapsed_ms: 200,
    captured_frames: 3,
    detected_frames: 3,
    usable_frames: 3,
    enhanced_frames: 0,
    profile_count: 1,
  })
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="presence" />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "立即核验" }))
  expect(
    await screen.findByText("身份匹配；在场状态已变化，请重新核验。")
  ).toBeVisible()
  expect(screen.queryByText("已确认你仍在电脑前。")).toBeNull()
})

it("supports temporary mute presets and camera meeting protection in quiet rules", async () => {
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="quiet" />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "30 分钟" }))
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith(
      expect.objectContaining({
        muted: false,
        muted_until: expect.any(Number),
      })
    )
  )
  fireEvent.click(screen.getByLabelText("摄像头被其他应用占用时暂缓播报"))
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ pause_during_camera: false })
  )
})

it("exposes Focus Assist, ICS calendar subscription, and media ducking on Windows", async () => {
  snapshot.capabilities = { platform: "windows" }
  snapshot.settings = { ...snapshot.settings, calendar_enabled: true }
  render(
    <WorkspaceProvider>
      <SettingsPage initialSection="quiet" />
    </WorkspaceProvider>
  )
  expect(
    await screen.findByRole("switch", { name: "跟随系统专注模式" })
  ).toBeVisible()
  const icsInput = screen.getByLabelText("ICS 日历订阅链接（只读）")
  fireEvent.change(icsInput, {
    target: { value: "  webcal://calendar.example.com/feed.ics  " },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存日历订阅" }))
  await waitFor(() =>
    expect(api.secret).toHaveBeenCalledWith(
      "calendar_ics",
      "webcal://calendar.example.com/feed.ics",
      undefined
    )
  )

  fireEvent.click(screen.getByRole("button", { name: "声音与字幕" }))
  expect(
    await screen.findByRole("switch", { name: "播报时降低其他媒体音量" })
  ).toBeVisible()
})
