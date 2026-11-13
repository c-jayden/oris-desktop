// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot } from "@/lib/api"
import { WorkspaceProvider } from "@/lib/workspace"
import { ConnectionsPage } from "./connections"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: () => false,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      mailSetup: vi.fn(),
      createSource: vi.fn(),
      saveSource: vi.fn(),
      secret: vi.fn(),
      onChanged: vi.fn().mockResolvedValue(() => {}),
      notificationApps: vi
        .fn()
        .mockResolvedValue([{ name: "日历", bundle_id: "com.apple.iCal" }]),
    },
  }
})
beforeEach(() => {
  localStorage.clear()
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  vi.mocked(api.snapshot).mockResolvedValue({ ...previewSnapshot, sources: [] })
})

it("defaults to notifications and remembers user tabs across remounts", () => {
  const view = render(
    <WorkspaceProvider>
      <ConnectionsPage />
    </WorkspaceProvider>
  )
  expect(screen.getByRole("tab", { name: "系统通知" })).toHaveAttribute(
    "aria-selected",
    "true"
  )
  for (const tab of ["邮箱", "外部请求"]) {
    fireEvent.mouseDown(screen.getByRole("tab", { name: tab }), {
      button: 0,
      ctrlKey: false,
    })
    view.rerender(
      <WorkspaceProvider>
        <div>Another menu</div>
      </WorkspaceProvider>
    )
    view.rerender(
      <WorkspaceProvider>
        <ConnectionsPage />
      </WorkspaceProvider>
    )
    expect(screen.getByRole("tab", { name: tab })).toHaveAttribute(
      "aria-selected",
      "true"
    )
  }
  view.rerender(
    <WorkspaceProvider>
      <ConnectionsPage key="guided" initialSection="mail" />
    </WorkspaceProvider>
  )
  expect(screen.getByRole("tab", { name: "邮箱" })).toHaveAttribute(
    "aria-selected",
    "true"
  )
})

it("keeps advanced mail fields discoverable and reveals invalid hidden fields", () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="mail" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  expect(screen.getByLabelText("邮箱账号")).toBeVisible()
  expect(screen.getByLabelText("IMAP 服务器")).not.toBeVisible()
  expect(screen.getByLabelText("TLS 端口")).not.toBeVisible()
  expect(screen.getByLabelText("来源名称")).not.toBeRequired()
  fireEvent.invalid(screen.getByLabelText("TLS 端口"))
  expect(screen.getByLabelText("TLS 端口")).toBeVisible()
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})
it("uses the same three tabs for guided setup", async () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="choose" />
    </WorkspaceProvider>
  )
  expect(screen.getByRole("tab", { name: "系统通知" })).toBeVisible()
  expect(screen.getByRole("tab", { name: "邮箱" })).toBeVisible()
  expect(screen.getByRole("tab", { name: "外部请求" })).toBeVisible()
})
it("selects notification apps without requiring a name or bundle ID", async () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  fireEvent.click(await screen.findByRole("button", { name: "日历" }))
  expect(screen.getByText("已选择 1 个应用，可多选。")).toBeVisible()
  fireEvent.mouseDown(screen.getByRole("tab", { name: "播报设置" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(
    screen.getByRole("switch", { name: "使用 AI 整理消息" })
  ).toHaveAttribute("aria-checked", "false")
  expect(screen.getByRole("button", { name: "保存来源" })).toBeEnabled()
  expect(screen.queryByLabelText("来源名称")).toBeNull()
  expect(screen.queryByLabelText("手动填写应用标识")).toBeNull()
  expect(screen.getByRole("tab", { name: "应用选择" })).toHaveAttribute(
    "aria-selected",
    "false"
  )
})
it("does not require an environment variable for a directly entered mail password", () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="mail" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  fireEvent.mouseDown(screen.getByRole("tab", { name: "连接" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(screen.getByLabelText("授权码或应用密码")).toBeVisible()
  expect(screen.queryByLabelText(".env 授权码变量")).toBeNull()
})

it("does not mix raw notification identifiers into the application picker", async () => {
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [],
    diagnostics: {
      ...previewSnapshot.diagnostics,
      notification_access: {
        apps: [{ bundle_id: "helper.123", name: "230313mzl4w4u92" }],
      },
    },
  })
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  expect(await screen.findByRole("button", { name: "日历" })).toBeVisible()
  expect(screen.queryByRole("button", { name: "230313mzl4w4u92" })).toBeNull()
})

it.each(["notification", "mail", "webhook"])(
  "keeps just one add action on the %s page",
  async (section) => {
    render(
      <WorkspaceProvider>
        <ConnectionsPage initialSection={section} />
      </WorkspaceProvider>
    )
    expect(screen.getAllByRole("button", { name: /添加/ })).toHaveLength(1)
    expect(
      screen.getByRole("button", {
        name: section === "webhook" ? "添加来源" : "添加",
      })
    ).toBeVisible()
  }
)

it("keeps app-managed file credentials editable without exposing generated variable names", async () => {
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    configuration: {
      store: "files",
      config_path: "fixture/config.toml",
      env_path: "fixture/.env",
      log_path: "fixture/logs",
      client_theme_pending: false,
      overrides: [],
      legacy_migration: { attempted: true, pending: 0 },
    },
    sources: [
      {
        id: "fixture",
        name: "Fixture mail",
        kind: "mail",
        enabled: true,
        sensitivity: "normal",
        summary_enabled: false,
        token_hint: null,
        created_at: 1,
        config: {
          host: "imap.example.com",
          username: "fixture@example.com",
          port: 993,
          secret_env: "ORIS_MAIL_FIXTURE_PASSWORD",
          credential_mode: "managed",
          password_configured: true,
          credential_origin: "env_file",
        },
      },
    ],
  })
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="mail" />
    </WorkspaceProvider>
  )
  fireEvent.click(
    await screen.findByRole("button", { name: "编辑 Fixture mail" })
  )
  fireEvent.mouseDown(screen.getByRole("tab", { name: "连接" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(screen.getByLabelText("授权码或应用密码")).toBeEnabled()
  expect(screen.getByLabelText("授权码或应用密码")).toHaveValue("")
  expect(screen.queryByLabelText(".env 授权码变量")).toBeNull()
  expect(screen.getByText(/测试通过后才更新连接/)).toBeVisible()
})

it("selects multiple system apps without exposing editable source metadata", async () => {
  vi.mocked(api.notificationApps).mockResolvedValue([
    { name: "日历", bundle_id: "calendar" },
    { name: "提醒事项", bundle_id: "reminders" },
  ])
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  fireEvent.click(await screen.findByRole("button", { name: "日历" }))
  fireEvent.click(screen.getByRole("button", { name: "提醒事项" }))
  expect(screen.getByText("已选择 2 个应用，可多选。")).toBeVisible()
  expect(screen.queryByLabelText("显示名称")).toBeNull()
  expect(screen.queryByText("更多设置（选填）")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "日历" }))
  expect(screen.getByText("已选择 1 个应用，可多选。")).toBeVisible()
})

it("keeps integration examples in a drawer without exposing stored tokens", async () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="webhook" />
    </WorkspaceProvider>
  )
  expect(screen.queryByText(/POST http/)).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "接入方式与调用示例" }))
  expect(
    await screen.findByRole("dialog", { name: "接入方式与调用示例" })
  ).toBeVisible()
  expect(screen.getByText(/Authorization: Bearer <TOKEN>/)).toBeVisible()
  const writeText = vi.fn().mockResolvedValue(undefined)
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  })
  fireEvent.click(screen.getByRole("button", { name: "复制示例" }))
  expect(await screen.findByRole("status")).toHaveTextContent("已复制")
  expect(writeText).toHaveBeenCalledWith(
    expect.stringContaining("Authorization: Bearer <TOKEN>")
  )
})

it("tests an unsaved mailbox draft without saving it and preserves inputs on activation failure", async () => {
  const old = {
    id: "mail-fixture",
    name: "Fixture mail",
    kind: "mail" as const,
    enabled: true,
    sensitivity: "normal",
    summary_enabled: false,
    token_hint: null,
    created_at: 1,
    config: {
      host: "old.example.com",
      username: "fixture@example.com",
      port: 993,
      mailbox: "INBOX",
      credential_mode: "managed",
      secret_env: "ORIS_MAIL_FIXTURE_PASSWORD",
      password_configured: true,
    },
  }
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [old],
  })
  vi.mocked(api.mailSetup)
    .mockResolvedValueOnce({
      saved: false,
      activated: false,
      success: true,
      message: "只读成功",
    })
    .mockResolvedValueOnce({
      saved: true,
      activated: false,
      success: false,
      message: "草稿已保存，未生效；原连接保持不变。认证失败",
    })
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="mail" />
    </WorkspaceProvider>
  )
  expect(screen.queryByRole("button", { name: "测试" })).toBeNull()
  fireEvent.click(
    await screen.findByRole("button", { name: "编辑 Fixture mail" })
  )
  fireEvent.change(screen.getByLabelText("IMAP 服务器"), {
    target: { value: "draft.example.com" },
  })
  fireEvent.click(screen.getByRole("button", { name: "测试连接" }))
  expect(
    await screen.findByText("草稿只读测试成功，尚未保存或切换采集配置。")
  ).toBeVisible()
  expect(api.mailSetup).toHaveBeenLastCalledWith(
    expect.objectContaining({
      config: expect.objectContaining({ host: "draft.example.com" }),
    }),
    "",
    false
  )
  expect(api.createSource).not.toHaveBeenCalled()
  expect(api.saveSource).not.toHaveBeenCalled()
  expect(api.secret).not.toHaveBeenCalled()
  fireEvent.change(screen.getByLabelText("授权码或应用密码"), {
    target: { value: "fixture-new-code" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存并测试" }))
  expect(await screen.findByText(/草稿已保存，未生效/)).toBeVisible()
  expect(screen.getByLabelText("授权码或应用密码")).toHaveValue(
    "fixture-new-code"
  )
  expect(screen.getByLabelText("IMAP 服务器")).toHaveValue("draft.example.com")
  expect(old.config.host).toBe("old.example.com")
  fireEvent.click(screen.getByRole("button", { name: "取消" }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
})

it("shows actual bound addresses and links to the single connection-settings editor", async () => {
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    settings: {
      ...previewSnapshot.settings,
      server: { enabled: true, host: "0.0.0.0", port: 17654 },
    },
    diagnostics: {
      ...previewSnapshot.diagnostics,
      api_running: true,
      api_bound: { enabled: true, host: "0.0.0.0", port: 17654 },
      api_addresses: [
        {
          interface: "en0",
          address: "192.168.8.2",
          url: "http://192.168.8.2:17654",
          private: true,
        },
        {
          interface: "utun2",
          address: "10.0.0.2",
          url: "http://10.0.0.2:17654",
          private: true,
        },
      ],
    },
  })
  const navigate = vi.fn()
  render(
    <WorkspaceProvider>
      <ConnectionsPage
        initialSection="webhook"
        onConnectionSettings={navigate}
      />
    </WorkspaceProvider>
  )
  expect(await screen.findByText("http://127.0.0.1:17654")).toBeVisible()
  expect(screen.getByText("http://192.168.8.2:17654")).toBeVisible()
  expect(screen.queryByText(/http:\/\/0\.0\.0\.0/)).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "连接设置" }))
  expect(navigate).toHaveBeenCalledTimes(1)
  expect(screen.queryByLabelText("端口")).toBeNull()
})
it("does not let saved mail review state override the last user-selected source tab", () => {
  const reviewResume = {
    source: "mail",
    preset: "custom",
    from: "2026-10-01",
    through: "2026-10-07",
    selected: "old-review",
  }
  const view = render(
    <WorkspaceProvider>
      <ConnectionsPage reviewResume={reviewResume} />
    </WorkspaceProvider>
  )
  for (const name of ["外部请求", "邮箱", "系统通知"]) {
    fireEvent.mouseDown(screen.getByRole("tab", { name }), {
      button: 0,
      ctrlKey: false,
    })
    view.rerender(
      <WorkspaceProvider>
        <div>Other menu</div>
      </WorkspaceProvider>
    )
    view.rerender(
      <WorkspaceProvider>
        <ConnectionsPage reviewResume={reviewResume} />
      </WorkspaceProvider>
    )
    expect(screen.getByRole("tab", { name })).toHaveAttribute(
      "aria-selected",
      "true"
    )
    expect(screen.queryByRole("dialog")).toBeNull()
  }
})
it("keeps webhook debounce off by default and saves only after explicit submit", async () => {
  const source = {
    id: "external",
    name: "Fixture",
    kind: "webhook" as const,
    enabled: true,
    sensitivity: "normal",
    summary_enabled: false,
    token_hint: null,
    created_at: 1,
    config: {},
  }
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [source],
  })
  vi.mocked(api.saveSource).mockResolvedValue(source)
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="webhook" />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "编辑 Fixture" }))
  const toggle = screen.getByRole("switch", { name: "合并短时间内的消息" })
  expect(toggle).toHaveAttribute("aria-checked", "false")
  fireEvent.click(toggle)
  expect(screen.getByLabelText("等待后续消息（秒）")).toHaveValue(5)
  expect(api.saveSource).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "保存来源" }))
  await waitFor(() =>
    expect(api.saveSource).toHaveBeenCalledWith(
      expect.objectContaining({
        config: expect.objectContaining({
          debounce_enabled: true,
          debounce_seconds: 5,
        }),
      })
    )
  )
})
it("consumes an explicit mail-review return once, then honors later tab choices", async () => {
  const draft = {
    source: "mail",
    preset: "custom",
    from: "2026-10-01",
    through: "2026-10-07",
    selected: "old-review",
  }
  const view = render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="mail-review" reviewResume={draft} />
    </WorkspaceProvider>
  )
  expect(screen.getByRole("dialog")).toBeVisible()
  fireEvent.click(screen.getAllByRole("button", { name: "关闭" })[0])
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  fireEvent.mouseDown(screen.getByRole("tab", { name: "外部请求" }), {
    button: 0,
    ctrlKey: false,
  })
  fireEvent.mouseDown(screen.getByRole("tab", { name: "邮箱" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(screen.queryByRole("dialog")).toBeNull()
  fireEvent.mouseDown(screen.getByRole("tab", { name: "外部请求" }), {
    button: 0,
    ctrlKey: false,
  })
  view.rerender(
    <WorkspaceProvider>
      <div>AI settings</div>
    </WorkspaceProvider>
  )
  view.rerender(
    <WorkspaceProvider>
      <ConnectionsPage reviewResume={draft} />
    </WorkspaceProvider>
  )
  expect(screen.getByRole("tab", { name: "外部请求" })).toHaveAttribute(
    "aria-selected",
    "true"
  )
  expect(screen.queryByRole("dialog")).toBeNull()
})

it("saves notification speech options atomically and keeps the AI preference under sender-only mode", async () => {
  const source = {
    id: "wechat",
    revision: 4,
    name: "微信",
    kind: "notification" as const,
    enabled: true,
    sensitivity: "normal",
    summary_enabled: false,
    token_hint: null,
    created_at: 1,
    config: { bundle_id: "com.tencent.xinWeChat" },
  }
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [source],
  })
  const save = vi
    .spyOn(api, "saveNotificationApps")
    .mockResolvedValue(undefined)
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "编辑 微信" }))
  expect(screen.getByRole("tab", { name: "播报设置" })).toHaveAttribute(
    "aria-selected",
    "true"
  )
  const ai = screen.getByRole("switch", { name: "使用 AI 整理消息" })
  expect(ai).toHaveAttribute("aria-checked", "false")
  expect(screen.getByLabelText("等待后续消息（秒）")).toHaveValue(30)
  fireEvent.click(ai)
  fireEvent.click(screen.getByRole("switch", { name: "仅播报发件人" }))
  expect(ai).toBeDisabled()
  expect(ai).toHaveAttribute("aria-checked", "true")
  expect(save).not.toHaveBeenCalled()
  fireEvent.mouseDown(screen.getByRole("tab", { name: "应用选择" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(screen.queryByRole("switch", { name: "仅播报发件人" })).toBeNull()
  fireEvent.mouseDown(screen.getByRole("tab", { name: "播报设置" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(ai).toHaveAttribute("aria-checked", "true")
  fireEvent.click(screen.getByRole("button", { name: "保存来源" }))
  await waitFor(() =>
    expect(save).toHaveBeenCalledWith(["com.tencent.xinWeChat"], "wechat", 4, {
      summary_enabled: true,
      sender_only: true,
      debounce_enabled: true,
      debounce_seconds: 30,
    })
  )
  save.mockRestore()
})

it("retains notification form values on save failure", async () => {
  const source = {
    id: "wechat",
    name: "微信",
    kind: "notification" as const,
    enabled: true,
    sensitivity: "normal",
    summary_enabled: false,
    token_hint: null,
    created_at: 1,
    config: { bundle_id: "com.tencent.xinWeChat" },
  }
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [source],
  })
  const save = vi
    .spyOn(api, "saveNotificationApps")
    .mockRejectedValue(new Error("Save failed"))
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "编辑 微信" }))
  fireEvent.click(screen.getByRole("switch", { name: "仅播报发件人" }))
  fireEvent.change(screen.getByLabelText("等待后续消息（秒）"), {
    target: { value: "45" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存来源" }))
  await waitFor(() => expect(save).toHaveBeenCalled())
  expect(screen.getByRole("dialog")).toBeVisible()
  expect(screen.getByRole("switch", { name: "仅播报发件人" })).toHaveAttribute(
    "aria-checked",
    "true"
  )
  expect(screen.getByLabelText("等待后续消息（秒）")).toHaveValue(45)
  save.mockRestore()
})

it("uses one add-source entry with AI and batching off", () => {
  const previous = previewSnapshot.diagnostics.api_running
  previewSnapshot.diagnostics.api_running = true
  try {
    render(
      <WorkspaceProvider>
        <ConnectionsPage initialSection="webhook" />
      </WorkspaceProvider>
    )
    fireEvent.click(screen.getByRole("button", { name: "添加来源" }))
    expect(screen.getByLabelText("来源名称")).toHaveValue("")
    expect(
      screen.getByRole("switch", { name: "使用 AI 整理消息" })
    ).toHaveAttribute("aria-checked", "false")
    expect(
      screen.getByRole("switch", { name: "合并短时间内的消息" })
    ).toHaveAttribute("aria-checked", "false")
  } finally {
    previewSnapshot.diagnostics.api_running = previous
  }
})
