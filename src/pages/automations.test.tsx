// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Snapshot, type AutomationRun } from "@/lib/api"
import { AutomationsPage } from "./automations"
let snapshot: Snapshot
vi.mock("@/lib/workspace", () => ({ useWorkspace: () => ({ snapshot, pending: new Set(), perform: vi.fn(), confirm: vi.fn() }) }))
vi.mock("@/lib/api", async (original) => { const actual = await original<typeof import("@/lib/api")>(); return { ...actual, api: { ...actual.api, automationRuns: vi.fn() } } })
const run = (id: string, started_at: number): AutomationRun => ({ id, rule_id: "rule", rule_name: id, event: "speech.completed", started_at, finished_at: null, success: false, output: "", error: null })
beforeEach(() => { vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} }); snapshot = { ...previewSnapshot }; vi.mocked(api.automationRuns).mockResolvedValue({ items: [], next_cursor: null }) })
afterEach(() => { cleanup(); vi.clearAllMocks(); vi.unstubAllGlobals() })
it("shows only the newest execution and loads older history on demand", async () => {
  snapshot = { ...snapshot, automation_runs: [run("older", 1), run("newest", 5)] }
  vi.mocked(api.automationRuns).mockResolvedValueOnce({ items: [run("newest", 5)], next_cursor: [5,"newest"] }).mockResolvedValueOnce({ items: [run("older", 1)], next_cursor: null })
  render(<AutomationsPage />)
  expect(screen.queryByText("older")).toBeNull()
  expect(screen.getByText("newest")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "查看全部" }))
  const dialog = await screen.findByRole("dialog", { name: "全部执行历史" })
  fireEvent.click(await within(dialog).findByRole("button", { name: "加载更多" }))
  expect(await within(dialog).findByText("older")).toBeVisible()
  expect(api.automationRuns).toHaveBeenLastCalledWith([5,"newest"])
  expect(within(dialog).queryByRole("button", { name: "加载更多" })).toBeNull()
})
it("preserves automation fields across tabs and reveals invalid advanced fields", async () => {
  render(<AutomationsPage />)
  expect(screen.queryByText("最近一次执行")).toBeNull()
  expect(screen.queryByRole("button", { name: "查看全部" })).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "添加规则" }))
  const name = screen.getByLabelText("名称")
  fireEvent.change(name, { target: { value: "Keep this name" } })
  const path = screen.getByLabelText("手动填写程序路径")
  expect(path).not.toBeVisible()
  fireEvent.mouseDown(screen.getByRole("tab", { name: "参数与高级设置" }), { button: 0, ctrlKey: false })
  fireEvent.change(path, { target: { value: "/tmp/fixture-script" } })
  fireEvent.mouseDown(screen.getByRole("tab", { name: "基本设置" }), { button: 0, ctrlKey: false })
  expect(name).toHaveValue("Keep this name")
  expect(path).toHaveValue("/tmp/fixture-script")
  fireEvent.invalid(path)
  await waitFor(() => expect(path).toBeVisible())
  expect(screen.getByRole("button", { name: "保存自动化" })).toBeVisible()
})
it("navigates an execution inside one drawer and restores focus on return", async () => {
  snapshot = { ...snapshot, automation_runs: [run("latest", 5)] }
  vi.mocked(api.automationRuns).mockResolvedValue({ items: [run("latest", 5)], next_cursor: null })
  render(<AutomationsPage />)
  fireEvent.click(screen.getByRole("button", { name: "查看全部" }))
  const drawer = await screen.findByRole("dialog", { name: "全部执行历史" })
  fireEvent.click(await within(drawer).findByRole("button", { name: "详情" }))
  const back = await screen.findByRole("button", { name: "返回执行历史" })
  await waitFor(() => expect(back).toHaveFocus())
  expect(screen.getAllByRole("dialog")).toHaveLength(1)
  fireEvent.click(back)
  await waitFor(() => expect(within(drawer).getByRole("button", { name: "详情" })).toHaveFocus())
})
it("keeps refresh failures visible while reading an execution", async () => {
  snapshot = { ...snapshot, automation_runs: [run("latest", 5)] }
  vi.mocked(api.automationRuns).mockResolvedValueOnce({ items: [run("latest", 5)], next_cursor: null }).mockRejectedValueOnce(new Error("fixture"))
  render(<AutomationsPage />)
  fireEvent.click(screen.getByRole("button", { name: "查看全部" }))
  const drawer = await screen.findByRole("dialog", { name: "全部执行历史" })
  fireEvent.click(await within(drawer).findByRole("button", { name: "详情" }))
  fireEvent.click(within(drawer).getByRole("button", { name: "刷新" }))
  expect(await within(drawer).findByRole("alert")).toHaveTextContent("无法读取执行历史")
  expect(within(drawer).getByRole("button", { name: "返回执行历史" })).toBeVisible()
})
