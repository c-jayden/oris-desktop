// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api } from "@/lib/api"
import { AppPicker } from "./app-picker"
vi.mock("@/lib/api", () => ({ api: { notificationApps: vi.fn() } }))
const icon =
  "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVQIHWP4z8DwHwAFgAI/ScLbtAAAAABJRU5ErkJggg=="
afterEach(() => {
  cleanup()
  vi.resetAllMocks()
})
it("shows native icons without changing the accessible app name", async () => {
  vi.mocked(api.notificationApps).mockResolvedValue([
    { bundle_id: "app.calendar", name: "日历", icon },
  ])
  const select = vi.fn()
  render(<AppPicker value="" onSelect={select} excluded={[]} />)
  const app = await screen.findByRole("button", { name: "日历" })
  expect(app.querySelector("img")).toHaveAttribute("src", icon)
  fireEvent.click(app)
  expect(select).toHaveBeenCalledWith(
    expect.objectContaining({ bundle_id: "app.calendar" })
  )
  fireEvent.error(app.querySelector("img")!)
  expect(app.querySelector("img")).toBeNull()
  expect(app.querySelector("svg")).not.toBeNull()
})
it("keeps an old manual selection without inserting it into the installed app list", async () => {
  vi.mocked(api.notificationApps).mockResolvedValue([
    { bundle_id: "app.calendar", name: "日历" },
  ])
  render(
    <AppPicker
      value="legacy.helper"
      selectedApp={{ bundle_id: "legacy.helper", name: "旧辅助进程" }}
      onSelect={() => {}}
      excluded={[]}
    />
  )
  expect(await screen.findByRole("button", { name: "日历" })).toBeVisible()
  expect(screen.queryByRole("button", { name: "旧辅助进程" })).toBeNull()
  expect(screen.getByText("已选择：旧辅助进程")).toBeVisible()
})

it("filters by initials while keeping the localized name and selection", async () => {
  vi.mocked(api.notificationApps).mockResolvedValue([
    { bundle_id: "wechat", name: "微信", aliases: ["WeChat"] },
    { bundle_id: "calendar", name: "日历" },
  ])
  const select = vi.fn()
  render(<AppPicker value="" onSelect={select} excluded={[]} />)
  await screen.findByRole("button", { name: "微信" })
  fireEvent.change(screen.getByRole("textbox", { name: "搜索应用" }), {
    target: { value: "wx" },
  })
  expect(screen.queryByRole("button", { name: "日历" })).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "微信" }))
  expect(select).toHaveBeenCalledWith(
    expect.objectContaining({ bundle_id: "wechat", name: "微信" })
  )
})
