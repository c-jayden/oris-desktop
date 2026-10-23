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
import { api, previewSnapshot, type Source } from "@/lib/api"
import { WorkspaceProvider } from "@/lib/workspace"
import { SmsSettings } from "./sms-settings"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      saveSource: vi.fn().mockResolvedValue({}),
      saveSmsTopics: vi.fn().mockResolvedValue({}),
      createSource: vi.fn().mockResolvedValue({}),
      recheckSms: vi.fn().mockResolvedValue(undefined),
      presence: vi.fn().mockResolvedValue(undefined),
      onChanged: vi.fn().mockResolvedValue(() => {}),
    },
  }
})
const source: Source = {
  id: "sms",
  name: "短信",
  kind: "sms",
  enabled: false,
  sensitivity: "normal",
  summary_enabled: false,
  token_hint: null,
  created_at: 0,
  config: { exclude_keywords: [] },
}
function setup(sources: Source[] = [source]) {
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources,
    diagnostics: {
      ...previewSnapshot.diagnostics,
      sms: {
        available: false,
        status: "permission_required",
        message: "系统拒绝读取，需要完整磁盘访问。",
      },
    },
  })
  render(
    <WorkspaceProvider>
      <SmsSettings />
    </WorkspaceProvider>
  )
}
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})
it("shows actual permission limits and never enables capture or fills example exclusions", async () => {
  setup()
  expect(await screen.findByText("需要允许读取短信")).toBeVisible()
  expect(
    screen.getByRole("textbox", { name: "忽略这些主题的短信" })
  ).toHaveValue("")
  expect(
    screen.getByRole("switch", { name: "接收新的服务短信" })
  ).not.toBeChecked()
  expect(api.saveSource).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "打开系统设置" }))
  await waitFor(() =>
    expect(api.presence).toHaveBeenCalledWith("open_full_disk_settings")
  )
})
it("saves only user-provided exclusions without enabling the source", async () => {
  setup()
  const input = await screen.findByRole("textbox", {
    name: "忽略这些主题的短信",
  })
  fireEvent.change(input, { target: { value: "活动推广" } })
  fireEvent.keyDown(input, { key: "Enter" })
  await waitFor(() =>
    expect(api.saveSmsTopics).toHaveBeenCalledWith("sms", ["活动推广"], 0)
  )
  expect(api.saveSource).not.toHaveBeenCalled()
  expect(screen.queryByRole("button", { name: "保存排除词" })).toBeNull()
})
it("explains notification overlap and disables it only after the user's action", async () => {
  setup([
    source,
    {
      ...source,
      id: "messages",
      name: "信息",
      kind: "notification",
      enabled: true,
      config: { bundle_id: "com.apple.MobileSMS" },
    },
  ])
  expect(await screen.findByText("「信息」系统通知也已选择")).toBeVisible()
  expect(api.saveSource).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "停用信息系统通知来源" }))
  await waitFor(() =>
    expect(api.saveSource).toHaveBeenCalledWith(
      expect.objectContaining({ id: "messages", enabled: false })
    )
  )
})
it("creates a disabled source through the explicit add action", async () => {
  setup([])
  fireEvent.click(await screen.findByRole("button", { name: "添加短信来源" }))
  await waitFor(() =>
    expect(api.createSource).toHaveBeenCalledWith("短信", "sms")
  )
  expect(api.saveSource).not.toHaveBeenCalled()
})
it("keeps authorized SMS controls quiet and opens explanation in a right drawer", async () => {
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [source],
    diagnostics: {
      ...previewSnapshot.diagnostics,
      sms: { available: true, status: "readable" },
    },
  })
  render(
    <WorkspaceProvider>
      <SmsSettings />
    </WorkspaceProvider>
  )
  expect(await screen.findByText("读取权限可用")).toBeVisible()
  expect(screen.queryByRole("button", { name: "打开系统设置" })).toBeNull()
  expect(screen.queryByRole("button", { name: "检查读取权限" })).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "接入说明与兼容性" }))
  expect(
    await screen.findByRole("dialog", { name: "短信接入说明" })
  ).toHaveAttribute("data-side", "right")
  expect(api.saveSource).not.toHaveBeenCalled()
})
it("uses full AI readiness and routes configuration to the provided action", async () => {
  const configure = vi.fn()
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [source],
    summary_readiness: { ready: false, missing: ["service"] },
    secret_status: { ...previewSnapshot.secret_status, summary: true },
  })
  render(
    <WorkspaceProvider>
      <SmsSettings onConfigureAI={configure} />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "配置 AI 摘要" }))
  expect(configure).toHaveBeenCalledOnce()
})

it("serializes rapid topic additions and removals without overwriting the latest intent", async () => {
  let finish!: (value: Source) => void
  vi.mocked(api.saveSmsTopics).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  setup()
  const input = await screen.findByRole("textbox", {
    name: "忽略这些主题的短信",
  })
  for (const value of ["活动推广", "配送进度"]) {
    fireEvent.change(input, { target: { value } })
    fireEvent.keyDown(input, { key: "Enter" })
  }
  fireEvent.click(screen.getByRole("button", { name: "移除主题 活动推广" }))
  await waitFor(() => expect(api.saveSmsTopics).toHaveBeenCalledTimes(1))
  expect(
    screen.getByRole("switch", { name: "接收新的服务短信" })
  ).toBeDisabled()
  finish(source)
  await waitFor(() => expect(api.saveSmsTopics).toHaveBeenCalledTimes(3))
  expect(api.saveSmsTopics).toHaveBeenLastCalledWith("sms", ["配送进度"], 0)
  expect(api.saveSource).not.toHaveBeenCalled()
})
it("keeps unsaved tags visible with retry after a failed automatic save", async () => {
  vi.mocked(api.saveSmsTopics).mockRejectedValueOnce(
    new Error("temporary failure")
  )
  setup()
  const input = await screen.findByRole("textbox", {
    name: "忽略这些主题的短信",
  })
  fireEvent.change(input, { target: { value: "活动推广" } })
  fireEvent.keyDown(input, { key: "Enter" })
  expect(await screen.findByText(/忽略主题未保存/)).toBeVisible()
  expect(screen.getByText("活动推广")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "重试保存" }))
  await waitFor(() => expect(api.saveSmsTopics).toHaveBeenCalledTimes(2))
  await waitFor(() => expect(screen.queryByText(/忽略主题未保存/)).toBeNull())
})

it("retains conflicting topic edits and reloads saved topics only after an explicit action", async () => {
  vi.mocked(api.saveSmsTopics).mockRejectedValueOnce(
    new Error("configuration_conflict: Changed")
  )
  setup([{ ...source, revision: 7 }])
  const input = await screen.findByRole("textbox", {
    name: "忽略这些主题的短信",
  })
  fireEvent.change(input, { target: { value: "Local draft topic" } })
  fireEvent.keyDown(input, { key: "Enter" })
  expect(
    await screen.findByRole("button", { name: "重新载入已保存的主题" })
  ).toBeVisible()
  expect(screen.getByText("Local draft topic")).toBeVisible()
  expect(api.saveSmsTopics).toHaveBeenCalledWith(
    "sms",
    ["Local draft topic"],
    7
  )
  fireEvent.click(screen.getByRole("button", { name: "重新载入已保存的主题" }))
  await waitFor(() =>
    expect(screen.queryByText("Local draft topic")).toBeNull()
  )
  expect(api.saveSmsTopics).toHaveBeenCalledOnce()
})
