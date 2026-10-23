// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import {
  api,
  previewSnapshot,
  type Snapshot,
  type AutomationRun,
} from "@/lib/api"
import { AutomationsPage } from "./automations"
import { AutomationRunRow } from "@/components/oris/automation-history"
let snapshot: Snapshot
const perform = vi.fn()
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot,
    pending: new Set(),
    perform,
    confirm: vi.fn(),
  }),
}))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      automationRuns: vi.fn(),
      automationRun: vi.fn(),
      automation: vi.fn(),
    },
  }
})
const run = (id: string, started_at: number): AutomationRun => ({
  id,
  rule_id: "rule",
  rule_name: id,
  event: "speech.completed",
  started_at,
  finished_at: null,
  success: false,
  output: "",
  error: null,
})
it.each([
  ["accepted", "等待执行"],
  ["running", "运行中"],
  ["outcome_unknown", "结果未知"],
  ["cancelled", "已取消"],
])("shows the durable %s state without guessing completion", (state, label) => {
  render(
    <AutomationRunRow
      run={{
        ...run("fixture", 1),
        state,
        finished_at:
          state === "outcome_unknown" || state === "cancelled" ? 2 : null,
      }}
    />
  )
  expect(screen.getByText(label)).toBeVisible()
  expect(screen.queryByText("完成")).toBeNull()
  expect(screen.queryByText("失败")).toBeNull()
})
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  snapshot = { ...previewSnapshot }
  vi.mocked(api.automationRuns).mockResolvedValue({
    items: [],
    next_cursor: null,
  })
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})
it("shows only the newest execution and loads older history on demand", async () => {
  snapshot = {
    ...snapshot,
    automation_runs: [run("older", 1), run("newest", 5)],
  }
  vi.mocked(api.automationRuns)
    .mockResolvedValueOnce({
      items: [run("newest", 5)],
      next_cursor: [5, "newest"],
    })
    .mockResolvedValueOnce({ items: [run("older", 1)], next_cursor: null })
  render(<AutomationsPage />)
  expect(screen.queryByText("older")).toBeNull()
  expect(screen.getByText("newest")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "查看全部" }))
  const dialog = await screen.findByRole("dialog", { name: "全部执行历史" })
  fireEvent.click(
    await within(dialog).findByRole("button", { name: "加载更多" })
  )
  expect(await within(dialog).findByText("older")).toBeVisible()
  expect(api.automationRuns).toHaveBeenLastCalledWith([5, "newest"])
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
  fireEvent.mouseDown(screen.getByRole("tab", { name: "参数与高级设置" }), {
    button: 0,
    ctrlKey: false,
  })
  fireEvent.change(path, { target: { value: "/tmp/fixture-script" } })
  fireEvent.mouseDown(screen.getByRole("tab", { name: "基本设置" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(name).toHaveValue("Keep this name")
  expect(path).toHaveValue("/tmp/fixture-script")
  fireEvent.invalid(path)
  await waitFor(() => expect(path).toBeVisible())
  expect(screen.getByRole("button", { name: "保存自动化" })).toBeVisible()
})
it("navigates an execution inside one drawer and restores focus on return", async () => {
  snapshot = { ...snapshot, automation_runs: [run("latest", 5)] }
  vi.mocked(api.automationRuns).mockResolvedValue({
    items: [run("latest", 5)],
    next_cursor: null,
  })
  render(<AutomationsPage />)
  fireEvent.click(screen.getByRole("button", { name: "查看全部" }))
  const drawer = await screen.findByRole("dialog", { name: "全部执行历史" })
  fireEvent.click(await within(drawer).findByRole("button", { name: "详情" }))
  const back = await screen.findByRole("button", { name: "返回执行历史" })
  await waitFor(() => expect(back).toHaveFocus())
  expect(screen.getAllByRole("dialog")).toHaveLength(1)
  fireEvent.click(back)
  await waitFor(() =>
    expect(within(drawer).getByRole("button", { name: "详情" })).toHaveFocus()
  )
})
it("keeps refresh failures visible while reading an execution", async () => {
  snapshot = { ...snapshot, automation_runs: [run("latest", 5)] }
  vi.mocked(api.automationRuns)
    .mockResolvedValueOnce({ items: [run("latest", 5)], next_cursor: null })
    .mockRejectedValueOnce(new Error("fixture"))
  render(<AutomationsPage />)
  fireEvent.click(screen.getByRole("button", { name: "查看全部" }))
  const drawer = await screen.findByRole("dialog", { name: "全部执行历史" })
  fireEvent.click(await within(drawer).findByRole("button", { name: "详情" }))
  fireEvent.click(within(drawer).getByRole("button", { name: "刷新" }))
  expect(await within(drawer).findByRole("alert")).toHaveTextContent(
    "无法读取执行历史"
  )
  expect(
    within(drawer).getByRole("button", { name: "返回执行历史" })
  ).toBeVisible()
})

it("loads a paged execution's output only when its detail drawer opens", async () => {
  snapshot = { ...snapshot, query_contract: "paged-v1" }
  const current = {
    ...run("execution", 1),
    state: "succeeded",
    finished_at: 2,
    success: true,
  }
  vi.mocked(api.automationRun).mockResolvedValue({
    ...current,
    output: "Explicitly requested process output",
  })
  render(<AutomationRunRow run={current} />)
  expect(api.automationRun).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "详情" }))
  expect(
    await screen.findByText("Explicitly requested process output")
  ).toBeVisible()
  expect(api.automationRun).toHaveBeenCalledWith("execution")
})

it("keeps a rule draft's original revision after a workspace refresh and a rejected save", async () => {
  const rule = {
    id: "fixture",
    name: "Fixture rule",
    trigger: "speech.completed",
    source_id: null,
    enabled: false,
    executable: "/tmp/fixture-script",
    args: [],
    timeout_seconds: 30,
    revision: 7,
  }
  snapshot = { ...snapshot, automations: [rule] }
  perform.mockImplementation(
    async (_key: string, task: () => Promise<unknown>) => {
      try {
        await task()
        return true
      } catch {
        return false
      }
    }
  )
  vi.mocked(api.automation).mockRejectedValueOnce(
    new Error("configuration_conflict: Changed")
  )
  const view = render(<AutomationsPage />)
  fireEvent.click(screen.getByRole("button", { name: "编辑 Fixture rule" }))
  fireEvent.change(screen.getByLabelText("名称"), {
    target: { value: "Local draft" },
  })
  snapshot = {
    ...snapshot,
    automations: [{ ...rule, name: "Other window", revision: 9 }],
  }
  view.rerender(<AutomationsPage />)
  fireEvent.click(screen.getByRole("button", { name: "保存自动化" }))
  await waitFor(() =>
    expect(api.automation).toHaveBeenCalledWith(
      expect.objectContaining({ name: "Local draft", revision: 7 })
    )
  )
  expect(screen.getByRole("dialog", { name: "编辑自动化" })).toBeVisible()
  expect(screen.getByLabelText("名称")).toHaveValue("Local draft")
})
