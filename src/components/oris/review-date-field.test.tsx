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
import { ReviewDateField } from "./review-date-field"
afterEach(cleanup)
it("uses a Chinese keyboard-accessible calendar with range bounds and no native date input", async () => {
  const change = vi.fn()
  render(
    <ReviewDateField
      label="结束日期"
      value="2026-10-07"
      min={new Date(2026, 9, 1)}
      max={new Date(2026, 9, 15)}
      onChange={change}
    />
  )
  fireEvent.click(screen.getByRole("button", { name: "结束日期" }))
  await waitFor(() =>
    expect(screen.getByRole("button", { name: /2026年10月7日/ })).toHaveFocus()
  )
  expect(
    await screen.findByRole("button", { name: /2026年10月16日/ })
  ).toBeDisabled()
  const day = screen.getByRole("button", { name: /2026年10月8日/ })
  fireEvent.click(day)
  expect(change).toHaveBeenCalledWith("2026-10-08")
  await waitFor(() =>
    expect(screen.queryByLabelText("结束日期日历")).toBeNull()
  )
  expect(document.querySelector('input[type="date"]')).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "结束日期" }))
  fireEvent.keyDown(screen.getByRole("button", { name: /2026年10月7日/ }), {
    key: "Escape",
  })
  await waitFor(() =>
    expect(screen.queryByLabelText("结束日期日历")).toBeNull()
  )
  expect(change).toHaveBeenCalledTimes(1)
})
