// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { FeedbackToast } from "./feedback-toast"

beforeEach(() => vi.useFakeTimers())
afterEach(() => {
  cleanup()
  vi.useRealTimers()
})
const advance = (ms: number) =>
  act(() => {
    vi.advanceTimersByTime(ms)
  })
const feedback = { id: 1, message: "Selectable connection error", error: true }

it("dismisses an error after five seconds and cleans up on navigation", () => {
  const dismiss = vi.fn()
  const view = render(<FeedbackToast feedback={feedback} onDismiss={dismiss} />)
  advance(4999)
  expect(dismiss).not.toHaveBeenCalled()
  advance(1)
  expect(dismiss).toHaveBeenCalledTimes(1)
  view.rerender(
    <FeedbackToast feedback={{ ...feedback, id: 2 }} onDismiss={dismiss} />
  )
  view.unmount()
  advance(10000)
  expect(dismiss).toHaveBeenCalledTimes(1)
})

it("pauses while hovered or focused and grants three seconds after both leave", () => {
  const dismiss = vi.fn()
  render(<FeedbackToast feedback={feedback} onDismiss={dismiss} />)
  const copy = screen.getByText(feedback.message)
  const toast = copy.closest('[data-state="open"]')!
  advance(4000)
  fireEvent.pointerEnter(toast)
  advance(10000)
  expect(dismiss).not.toHaveBeenCalled()
  fireEvent.focus(copy)
  fireEvent.pointerLeave(toast)
  advance(10000)
  expect(dismiss).not.toHaveBeenCalled()
  fireEvent.blur(copy, { relatedTarget: document.body })
  advance(2999)
  expect(dismiss).not.toHaveBeenCalled()
  advance(1)
  expect(dismiss).toHaveBeenCalledTimes(1)
})

it("keeps the same text node for repeated errors and replaces the old deadline", () => {
  const dismiss = vi.fn()
  const view = render(<FeedbackToast feedback={feedback} onDismiss={dismiss} />)
  const copy = screen.getByText(feedback.message)
  advance(4000)
  view.rerender(
    <FeedbackToast feedback={{ ...feedback, id: 2 }} onDismiss={dismiss} />
  )
  expect(screen.getByText(feedback.message)).toBe(copy)
  advance(1000)
  expect(dismiss).not.toHaveBeenCalled()
  advance(4000)
  expect(dismiss).toHaveBeenCalledTimes(1)
})
