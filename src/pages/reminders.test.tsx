// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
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

vi.mock("@/lib/api", () => ({
  desktopAvailable: () => true,
  api: { reminders: vi.fn(), createReminder: vi.fn(), job: vi.fn() },
}))
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    pending: new Set(),
    snapshot: { presence: { output_muted: true } },
    perform: async (_key: string, action: () => Promise<unknown>) => {
      await action()
      return true
    },
  }),
}))
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})
it("keeps spoken reminders pending until the user marks them complete", async () => {
  vi.mocked(api.reminders).mockResolvedValue([
    {
      id: "fixture",
      text: "Bring documents",
      ready_at: Date.now() - 1000,
      status: "completed",
      handled: false,
    },
  ] as never)
  render(<RemindersPage />)
  expect(await screen.findByText("Bring documents")).toBeVisible()
  expect(screen.getByText(/已播报，待完成/)).toBeVisible()
  expect(screen.getByText("系统或播报音量已静音，等待恢复声音")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "10 分钟后" }))
  await waitFor(() => expect(api.job).toHaveBeenCalledWith("fixture", "snooze"))
  fireEvent.click(screen.getByRole("button", { name: "已完成" }))
  await waitFor(() =>
    expect(api.job).toHaveBeenCalledWith("fixture", "handled")
  )
})
it("creates a timed reminder without requesting immediate speech", async () => {
  vi.mocked(api.reminders).mockResolvedValue([])
  render(<RemindersPage />)
  await screen.findByText("暂时没有待完成的提醒")
  fireEvent.change(screen.getByLabelText("提醒内容"), {
    target: { value: "Bring documents" },
  })
  fireEvent.change(screen.getByLabelText("提醒时间"), {
    target: { value: "2027-01-02T09:30" },
  })
  fireEvent.click(screen.getByRole("button", { name: "添加提醒" }))
  await waitFor(() =>
    expect(api.createReminder).toHaveBeenCalledWith(
      "Bring documents",
      new Date("2027-01-02T09:30").getTime()
    )
  )
  expect(api.job).not.toHaveBeenCalled()
})
