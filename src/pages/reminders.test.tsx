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
import { api } from "@/lib/api"
import { RemindersPage } from "./reminders"
import type { ReminderPlan } from "@/lib/reminders"
vi.mock("@/lib/api", () => ({
  desktopAvailable: () => true,
  api: {
    reminders: vi.fn(),
    draftReminders: vi.fn(),
    reminderPlans: vi.fn(),
    previewReminderBatch: vi.fn(),
    createReminderBatch: vi.fn(),
    reminderPlanAction: vi.fn(),
    updateReminderPlan: vi.fn(),
    job: vi.fn(),
  },
}))
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    pending: new Set(),
    snapshot: { settings: { summary: { model: "fixture-model" } } },
    perform: async (_key: string, action: () => Promise<unknown>) => {
      try {
        await action()
        return true
      } catch {
        return false
      }
    },
  }),
}))
beforeEach(() => {
  vi.mocked(api.reminders).mockResolvedValue([])
  vi.mocked(api.reminderPlans).mockResolvedValue([])
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  vi.mocked(api.previewReminderBatch).mockImplementation(async (batch) => ({
    batch,
    preview: batch.plans.map((plan) => ({
      plan,
      next_at: Date.now() + 60_000,
    })),
  }))
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})
it("keeps creation out of the main page and requires preview before a write", async () => {
  render(<RemindersPage />)
  await screen.findByText("让要记住的事，按时出现")
  expect(screen.queryByLabelText("提醒什么")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "新建提醒" }))
  fireEvent.change(screen.getByLabelText("提醒什么"), {
    target: { value: "Bring documents" },
  })
  fireEvent.click(screen.getByRole("button", { name: "预览计划" }))
  await screen.findByText("确认提醒计划")
  expect(api.createReminderBatch).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "创建 1 项计划" }))
  await waitFor(() => expect(api.createReminderBatch).toHaveBeenCalledOnce())
  expect(
    vi.mocked(api.createReminderBatch).mock.calls[0][0].plans[0]
  ).toMatchObject({ title: "Bring documents", schedule: { kind: "once" } })
})
it("creates from natural language, asks for missing details, then requires confirmation", async () => {
  const batch = {
    version: 1 as const,
    batch_id: "draft",
    plans: [
      {
        key: "daily",
        title: "整理资料",
        text: "整理资料",
        schedule: {
          kind: "daily" as const,
          timezone: "Asia/Shanghai",
          starts_on: "2030-01-01",
          times: ["08:30", "20:00"],
        },
        end: { count: 7, until: "2030-02-01T20:00:00+08:00" },
      },
    ],
  }
  vi.mocked(api.draftReminders)
    .mockResolvedValueOnce({ questions: ["早餐后几点提醒？"] })
    .mockResolvedValueOnce({
      questions: [],
      batch,
      preview: batch.plans.map((plan) => ({
        plan,
        next_at: Date.now() + 60_000,
      })),
    })
  render(<RemindersPage />)
  fireEvent.click(screen.getByRole("button", { name: "一句话创建" }))
  fireEvent.change(screen.getByLabelText("告诉 ORIS 你的安排"), {
    target: { value: "早餐后和晚上8点提醒整理资料，共7次，到一月底结束" },
  })
  fireEvent.click(screen.getByRole("button", { name: "生成提醒计划" }))
  expect(await screen.findByText("早餐后几点提醒？")).toBeVisible()
  expect(api.createReminderBatch).not.toHaveBeenCalled()
  fireEvent.change(screen.getByLabelText("补充信息"), {
    target: { value: "早餐后8点半，从2030年1月1日开始" },
  })
  fireEvent.click(screen.getByRole("button", { name: "补充并重新生成" }))
  await screen.findByText("确认提醒计划")
  expect(screen.getByText("共 7 次提醒")).toBeVisible()
  expect(screen.getByText(/结束于/)).toBeVisible()
  expect(api.createReminderBatch).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "创建 1 项计划" }))
  await waitFor(() =>
    expect(api.createReminderBatch).toHaveBeenCalledWith(batch)
  )
  expect(vi.mocked(api.draftReminders).mock.calls[1][1]).toContain("8点半")
})
it("snoozes only the occurrence, not its repeating plan", async () => {
  vi.mocked(api.reminders).mockResolvedValue([
    {
      id: "occurrence",
      title: "Bring documents",
      text: "Bring documents",
      status: "completed",
      handled: false,
    },
  ] as never)
  render(<RemindersPage />)
  await waitFor(() => expect(api.reminders).toHaveBeenCalled())
  fireEvent.mouseDown(screen.getByRole("tab", { name: /待处理/ }), {
    button: 0,
    ctrlKey: false,
  })
  await screen.findByText("Bring documents")
  fireEvent.click(screen.getByRole("button", { name: "10 分钟后" }))
  await waitFor(() =>
    expect(api.job).toHaveBeenCalledWith("occurrence", "snooze")
  )
  expect(api.reminderPlanAction).not.toHaveBeenCalled()
})
it("shows schedule and remaining count and pauses the selected plan", async () => {
  vi.mocked(api.reminderPlans).mockResolvedValue([
    {
      id: "plan",
      title: "Reading",
      key: "reading",
      text: "Read",
      source_id: "fixture",
      schedule: {
        kind: "daily",
        timezone: "Asia/Shanghai",
        starts_on: "2026-11-14",
        times: ["08:00", "20:00"],
      },
      end: { count: 7 },
      emitted: 2,
      next_at: Date.now() + 60_000,
      paused: false,
      cancelled: false,
      created_at: 0,
    },
  ] satisfies ReminderPlan[])
  render(<RemindersPage />)
  await screen.findByText("Reading")
  expect(screen.getByText(/已安排 2 \/ 7 次/)).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "暂停 Reading" }))
  await waitFor(() =>
    expect(api.reminderPlanAction).toHaveBeenCalledWith("plan", "pause")
  )
})

it("edits a paused plan without losing progress, timezone or combined end limits", async () => {
  const plan: ReminderPlan = {
    id: "edit",
    revision: 4,
    key: "stable",
    source_id: "fixture",
    title: "Before",
    text: "Original text",
    schedule: {
      kind: "daily",
      timezone: "America/New_York",
      starts_on: "2030-01-01",
      times: ["08:30", "20:00"],
    },
    end: { count: 7, until: "2030-02-01T23:59:00-05:00" },
    emitted: 2,
    paused: true,
    cancelled: false,
    next_at: Date.now() + 60_000,
    created_at: 0,
  }
  vi.mocked(api.reminderPlans).mockResolvedValue([plan])
  render(<RemindersPage />)
  await screen.findByText("Before")
  fireEvent.click(screen.getByRole("button", { name: "编辑 Before" }))
  expect(screen.getByLabelText("提醒什么")).toHaveValue("Before")
  expect(screen.getByRole("combobox", { name: "重复到" })).toHaveTextContent(
    "次数或截止时间，先到为止"
  )
  fireEvent.change(screen.getByLabelText("提醒什么"), {
    target: { value: "After" },
  })
  fireEvent.click(screen.getByRole("button", { name: "预览计划" }))
  await screen.findByText("确认修改")
  fireEvent.click(screen.getByRole("button", { name: "保存修改" }))
  await waitFor(() => expect(api.updateReminderPlan).toHaveBeenCalledOnce())
  const [id, input, revision] = vi.mocked(api.updateReminderPlan).mock.calls[0]
  expect(id).toBe("edit")
  expect(revision).toBe(4)
  expect(input).toMatchObject({
    key: "stable",
    title: "After",
    schedule: { timezone: "America/New_York" },
    end: { count: 7 },
  })
  expect(new Date(input.end!.until!).getTime()).toBe(
    new Date(plan.end!.until!).getTime()
  )
  expect(api.createReminderBatch).not.toHaveBeenCalled()
})

it("keeps default speech following the edited title", async () => {
  const plan: ReminderPlan = {
    id: "default-text",
    revision: 0,
    key: "stable",
    source_id: "fixture",
    title: "Before",
    text: "Before",
    schedule: {
      kind: "daily",
      timezone: "Asia/Shanghai",
      starts_on: "2030-01-01",
      times: ["09:00"],
    },
    emitted: 0,
    paused: false,
    cancelled: false,
    next_at: Date.now() + 60_000,
    created_at: 0,
  }
  vi.mocked(api.reminderPlans).mockResolvedValue([plan])
  render(<RemindersPage />)
  await screen.findByText("Before")
  fireEvent.click(screen.getByRole("button", { name: "编辑 Before" }))
  expect(screen.getByLabelText("播报内容（可选）")).toHaveValue("")
  fireEvent.change(screen.getByLabelText("提醒什么"), {
    target: { value: "After" },
  })
  fireEvent.click(screen.getByRole("button", { name: "预览计划" }))
  await screen.findByText("确认修改")
  fireEvent.click(screen.getByRole("button", { name: "保存修改" }))
  await waitFor(() => expect(api.updateReminderPlan).toHaveBeenCalledOnce())
  expect(vi.mocked(api.updateReminderPlan).mock.calls[0][1].text).toBe("After")
})

it("shows a localized validation error instead of throwing on cleared reminder time", async () => {
  render(<RemindersPage />)
  await screen.findByText("让要记住的事，按时出现")
  fireEvent.click(screen.getByRole("button", { name: "新建提醒" }))
  fireEvent.change(screen.getByLabelText("提醒什么"), {
    target: { value: "Check date validation" },
  })
  fireEvent.change(screen.getByLabelText("开始时间（时刻）"), {
    target: { value: "" },
  })
  fireEvent.click(screen.getByRole("button", { name: "预览计划" }))
  expect(await screen.findByText("请填写有效的提醒时间")).toBeVisible()
  expect(api.previewReminderBatch).not.toHaveBeenCalled()
})
