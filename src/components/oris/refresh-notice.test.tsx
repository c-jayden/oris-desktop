// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { RefreshNotice } from "./refresh-notice"
import type { Snapshot } from "@/lib/api"
const retry = vi.fn()
let check: Snapshot["refresh"]
const view = () => (
  <RefreshNotice
    check={check}
    sources={[]}
    locked={false}
    busy={false}
    onRetry={retry}
  />
)
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  vi.useFakeTimers()
  vi.setSystemTime(new Date("2026-10-21T10:00:00Z"))
  retry.mockClear()
  check = {
    id: "check-a",
    completed_at: Date.now(),
    errors: [],
    running: false,
    results: { mail: "已连接，等待新邮件" },
  }
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  vi.useRealTimers()
})
it("expires success once despite poll snapshots and navigation rerenders", () => {
  const { rerender } = render(view())
  expect(screen.getByText("消息检查完成")).toBeInTheDocument()
  act(() => vi.advanceTimersByTime(4000))
  check = { ...check, results: { ...check.results } }
  rerender(view())
  act(() => vi.advanceTimersByTime(2001))
  expect(screen.queryByText("消息检查完成")).toBeNull()
  rerender(view())
  expect(screen.queryByText("消息检查完成")).toBeNull()
  check = { ...check, id: "check-b", completed_at: Date.now() }
  rerender(view())
  expect(screen.getByText("消息检查完成")).toBeInTheDocument()
})
it("manual dismissal survives polling and identical results in a new check can display", () => {
  const { rerender } = render(view())
  fireEvent.click(screen.getByLabelText("关闭检查提示"))
  rerender(view())
  expect(screen.queryByText("消息检查完成")).toBeNull()
  check = { ...check, id: "check-b", completed_at: Date.now() }
  rerender(view())
  expect(screen.getByText("消息检查完成")).toBeInTheDocument()
})
it("retains a compact error entry with details and retry after dismissal", () => {
  check = {
    ...check,
    errors: ["mail"],
    results: { mail: "检查失败：连接超时" },
  }
  render(view())
  fireEvent.click(screen.getByLabelText("关闭检查提示"))
  expect(screen.queryByText("检查失败：连接超时")).toBeNull()
  expect(screen.getByText("部分检查未完成")).toBeInTheDocument()
  fireEvent.click(screen.getByText("查看结果"))
  expect(screen.getByText("检查失败：连接超时")).toBeInTheDocument()
  fireEvent.click(screen.getByText("重新检查并播报"))
  expect(retry).toHaveBeenCalledTimes(1)
})
it("keeps an opened success detail available after the transient notice expires", () => {
  render(view())
  fireEvent.click(screen.getByText("查看结果"))
  act(() => vi.advanceTimersByTime(7000))
  expect(screen.getByRole("dialog")).toBeInTheDocument()
})
it("suppresses in-progress and protected results", () => {
  check = { ...check, running: true }
  const { rerender } = render(view())
  expect(screen.queryByText("消息检查完成")).toBeNull()
  check = { ...check, running: false }
  rerender(
    <RefreshNotice
      check={check}
      sources={[]}
      locked
      busy={false}
      onRetry={retry}
    />
  )
  expect(screen.queryByText("消息检查完成")).toBeNull()
})
