// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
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
afterEach(() => { cleanup(); vi.clearAllMocks() })
it("shows actual permission limits and never enables capture or fills example exclusions", async () => {
  setup()
  expect(await screen.findByText("系统拒绝读取，需要完整磁盘访问。")).toBeVisible()
  expect(screen.getByRole("textbox", { name: "忽略包含这些词的短信" })).toHaveValue("")
  expect(screen.getByRole("switch", { name: "接收新的服务短信" })).not.toBeChecked()
  expect(api.saveSource).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "打开完整磁盘访问" }))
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
