// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { NotificationOriginals } from "./notification-originals"
import type { EventRecord } from "@/lib/api"

afterEach(cleanup)

it("groups each timestamp with its unmodified body and retains paging state", () => {
  const event: EventRecord = {
    id: "one",
    source_id: "chat",
    source: "Example app",
    source_kind: "notification",
    title: "Example sender",
    body: "发件人：这是消息正文的一部分\nKeep this text.",
    conversation_id: "sender",
    priority: "normal",
    sensitivity: "normal",
    handled: false,
    created_at: Date.parse("2026-10-25T10:04:17+08:00"),
  }
  const loadSources = vi.fn()
  const paging = { sources: true, busy: false, loadSources }
  const { rerender } = render(
    <NotificationOriginals events={[event]} fallbackText="" paging={paging} />
  )
  const item = screen.getByRole("listitem")
  expect(item.querySelector("time")).toHaveAttribute(
    "datetime",
    "2026-10-25T02:04:17.000Z"
  )
  expect(within(item).getByText(/Keep this text/)).toBeVisible()
  expect(item.textContent).toContain("发件人：这是消息正文的一部分")
  expect(screen.queryByText("Example sender")).toBeNull()
  expect(screen.queryByText("Example app")).toBeNull()
  expect(screen.queryByText("正文", { exact: true })).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "加载更多原始消息" }))
  expect(loadSources).toHaveBeenCalledOnce()
  rerender(
    <NotificationOriginals
      events={[event]}
      fallbackText=""
      paging={{ ...paging, busy: true }}
    />
  )
  expect(
    screen.getByRole("button", { name: "加载更多原始消息" })
  ).toBeDisabled()
  expect(
    within(screen.getByRole("listitem")).getByText(/Keep this text/)
  ).toBeVisible()
})
