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
import { api, previewSnapshot } from "@/lib/api"
import { HistoryLockSettings } from "./history-lock-settings"
const refresh = vi.fn().mockResolvedValue(true)
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot: previewSnapshot,
    refresh,
    confirm: vi.fn(),
  }),
}))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      configureHistoryPassword: vi.fn().mockResolvedValue(undefined),
    },
  }
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  previewSnapshot.history_lock.enabled = false
})
it("keeps password fields inside the modal, validates and discards drafts on close", async () => {
  render(<HistoryLockSettings />)
  expect(screen.queryByLabelText("再次输入密码")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "设置密码" }))
  fireEvent.change(screen.getByLabelText("设置密码"), {
    target: { value: "fixture-password" },
  })
  fireEvent.change(screen.getByLabelText("再次输入密码"), {
    target: { value: "different" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存" }))
  expect(await screen.findByRole("alert")).toHaveTextContent("不一致")
  expect(api.configureHistoryPassword).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "取消" }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  fireEvent.click(screen.getByRole("button", { name: "设置密码" }))
  expect(screen.getByLabelText("设置密码")).toHaveValue("")
})
it("does not show an old password and waits for actual save before closing", async () => {
  previewSnapshot.history_lock.enabled = true
  render(<HistoryLockSettings />)
  fireEvent.click(screen.getByRole("button", { name: "修改密码" }))
  expect(screen.getByLabelText("新密码")).toHaveValue("")
  fireEvent.change(screen.getByLabelText("新密码"), {
    target: { value: "fixture-password" },
  })
  fireEvent.change(screen.getByLabelText("再次输入密码"), {
    target: { value: "fixture-password" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存" }))
  await waitFor(() =>
    expect(api.configureHistoryPassword).toHaveBeenCalledWith(
      "fixture-password"
    )
  )
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
})
it("keeps the dialog open and reports a failed password change", async () => {
  vi.mocked(api.configureHistoryPassword).mockRejectedValueOnce(
    new Error("身份验证已过期")
  )
  render(<HistoryLockSettings />)
  fireEvent.click(screen.getByRole("button", { name: "设置密码" }))
  for (const label of ["设置密码", "再次输入密码"])
    fireEvent.change(screen.getByLabelText(label), {
      target: { value: "fixture-password" },
    })
  fireEvent.click(screen.getByRole("button", { name: "保存" }))
  expect(await screen.findByText("身份验证已过期")).toBeVisible()
  expect(screen.getByRole("dialog")).toBeVisible()
  expect(refresh).not.toHaveBeenCalled()
})
