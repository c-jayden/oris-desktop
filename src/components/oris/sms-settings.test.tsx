// @vitest-environment jsdom
import { beforeEach, afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Source } from "@/lib/api"
import { WorkspaceProvider } from "@/lib/workspace"
import { SmsSettings } from "./sms-settings"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return { ...actual, api: { ...actual.api, snapshot: vi.fn(), saveSource: vi.fn().mockResolvedValue({}), createSource: vi.fn().mockResolvedValue({}), recheckSms: vi.fn().mockResolvedValue(undefined), presence: vi.fn().mockResolvedValue(undefined), onChanged: vi.fn().mockResolvedValue(() => {}) } }
})
const source: Source = { id: "sms", name: "短信", kind: "sms", enabled: false, sensitivity: "normal", summary_enabled: false, token_hint: null, created_at: 0, config: { exclude_keywords: [] } }
function setup(sources: Source[] = [source]) {
  vi.mocked(api.snapshot).mockResolvedValue({ ...previewSnapshot, sources, diagnostics: { ...previewSnapshot.diagnostics, sms: { available: false, status: "permission_required", message: "系统拒绝读取，需要完整磁盘访问。" } } })
  render(<WorkspaceProvider><SmsSettings /></WorkspaceProvider>)
}
beforeEach(() => { vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} }) })
afterEach(() => { cleanup(); vi.clearAllMocks(); vi.unstubAllGlobals() })
it("shows actual permission limits and never enables capture or fills example exclusions", async () => {
  setup()
  expect(await screen.findByText("需要允许读取短信")).toBeVisible()
  expect(screen.getByRole("textbox", { name: "忽略包含这些词的短信" })).toHaveValue("")
  expect(screen.getByRole("switch", { name: "接收新的服务短信" })).not.toBeChecked()
  expect(api.saveSource).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "打开系统设置" }))
  await waitFor(() => expect(api.presence).toHaveBeenCalledWith("open_full_disk_settings"))
})
it("saves only user-provided exclusions without enabling the source", async () => {
  setup()
  const input = await screen.findByRole("textbox", { name: "忽略包含这些词的短信" })
  fireEvent.change(input, { target: { value: "退订，账户逾期" } })
  fireEvent.click(screen.getByRole("button", { name: "保存排除词" }))
  await waitFor(() => expect(api.saveSource).toHaveBeenCalledWith(expect.objectContaining({ enabled: false, config: { exclude_keywords: ["退订", "账户逾期"] } })))
})
it("explains notification overlap and disables it only after the user's action", async () => {
  setup([source, { ...source, id: "messages", name: "信息", kind: "notification", enabled: true, config: { bundle_id: "com.apple.MobileSMS" } }])
  expect(await screen.findByText("「信息」系统通知也已选择")).toBeVisible()
  expect(api.saveSource).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "停用信息系统通知来源" }))
  await waitFor(() => expect(api.saveSource).toHaveBeenCalledWith(expect.objectContaining({ id: "messages", enabled: false })))
})
it("creates a disabled source through the explicit add action", async () => {
  setup([])
  fireEvent.click(await screen.findByRole("button", { name: "添加短信来源" }))
  await waitFor(() => expect(api.createSource).toHaveBeenCalledWith("短信", "sms"))
  expect(api.saveSource).not.toHaveBeenCalled()
})
it("keeps authorized SMS controls quiet and opens explanation in a right drawer", async () => {
  vi.mocked(api.snapshot).mockResolvedValue({ ...previewSnapshot, sources: [source], diagnostics: { ...previewSnapshot.diagnostics, sms: { available: true, status: "readable" } } })
  render(<WorkspaceProvider><SmsSettings /></WorkspaceProvider>)
  expect(await screen.findByText("读取权限可用")).toBeVisible()
  expect(screen.queryByRole("button", { name: "打开系统设置" })).toBeNull()
  expect(screen.queryByRole("button", { name: "检查读取权限" })).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "接入说明与兼容性" }))
  expect(await screen.findByRole("dialog", { name: "短信接入说明" })).toHaveAttribute("data-side", "right")
  expect(api.saveSource).not.toHaveBeenCalled()
})
it("uses full AI readiness and routes configuration to the provided action", async () => {
  const configure = vi.fn()
  vi.mocked(api.snapshot).mockResolvedValue({ ...previewSnapshot, sources: [source], summary_readiness: { ready: false, missing: ["service"] }, secret_status: { ...previewSnapshot.secret_status, summary: true } })
  render(<WorkspaceProvider><SmsSettings onConfigureAI={configure} /></WorkspaceProvider>)
  fireEvent.click(await screen.findByRole("button", { name: "配置 AI 摘要" }))
  expect(configure).toHaveBeenCalledOnce()
})
