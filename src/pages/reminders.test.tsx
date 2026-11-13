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
