// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { Play } from "lucide-react"
import { BusyButton, NumberField } from "./form-controls"
afterEach(cleanup)
it("preserves the content slot while showing a loading overlay", () => {
  const { rerender } = render(
    <BusyButton>
      <Play />
      播放
    </BusyButton>
  )
  const content = screen
    .getByRole("button", { name: "播放" })
    .querySelector(".busy-button-content")
  rerender(
    <BusyButton busy>
      <Play />
      播放
    </BusyButton>
  )
  expect(screen.getByRole("button", { name: "播放" })).toHaveAttribute(
    "aria-busy",
    "true"
  )
  expect(screen.getByRole("button", { name: "播放" })).toBeDisabled()
  expect(content).toHaveAttribute("data-busy", "true")
  expect(content?.querySelectorAll("svg")).toHaveLength(1)
})

it("formats old float32 values without padding trailing zeros", () => {
  const { rerender } = render(
    <NumberField
      label="语速"
      value={1.2000000476837158}
      precision={2}
      onValueChange={() => {}}
    />
  )
  expect(screen.getByRole("spinbutton")).toHaveValue(1.2)
  rerender(
    <NumberField
      label="语速"
      value={1.25}
      precision={2}
      onValueChange={() => {}}
    />
  )
  expect(screen.getByRole("spinbutton")).toHaveValue(1.25)
})
it("keeps an empty required number empty and does not replace it with zero", () => {
  const onValueChange = vi.fn()
  render(
    <NumberField
      label="端口"
      value={993}
      required
      onValueChange={onValueChange}
    />
  )
  const input = screen.getByRole("spinbutton")
  fireEvent.change(input, { target: { value: "" } })
  fireEvent.blur(input)
  expect(input).toHaveValue(null)
  expect(input).toBeInvalid()
  expect(onValueChange).not.toHaveBeenCalled()
})
it("rounds on blur but leaves range validation intact", () => {
  const onValueChange = vi.fn()
  render(
    <NumberField
      label="音量"
      value={0.5}
      min={0}
      max={1}
      precision={1}
      step={0.1}
      onValueChange={onValueChange}
    />
  )
  const input = screen.getByRole("spinbutton")
  fireEvent.change(input, { target: { value: "0.76" } })
  fireEvent.blur(input)
  expect(onValueChange).toHaveBeenLastCalledWith(0.8)
  fireEvent.change(input, { target: { value: "2" } })
  expect(input).toBeInvalid()
})

it("steps by the configured amount and disables controls at the bounds", () => {
  const change = vi.fn()
  const { rerender } = render(
    <NumberField
      label="语速"
      value={1.2}
      onValueChange={change}
      precision={2}
      step={0.05}
      min={0.5}
      max={2}
    />
  )
  fireEvent.click(screen.getByRole("button", { name: "增加语速" }))
  expect(change).toHaveBeenLastCalledWith(1.25)
  expect(screen.getByRole("spinbutton")).toHaveValue(1.25)
  fireEvent.click(screen.getByRole("button", { name: "减少语速" }))
  expect(change).toHaveBeenLastCalledWith(1.2)
  // A fresh field starts at the upper bound.
  rerender(
    <NumberField
      key="max"
      label="语速"
      value={2}
      onValueChange={change}
      precision={2}
      step={0.05}
      min={0.5}
      max={2}
    />
  )
  expect(screen.getByRole("button", { name: "增加语速" })).toBeDisabled()
  expect(screen.getByRole("button", { name: "减少语速" })).toBeEnabled()
})
it("keeps custom step controls disabled for read-only fields", () => {
  render(
    <NumberField label="端口" value={993} onValueChange={() => {}} readOnly />
  )
  expect(screen.getByRole("button", { name: "增加端口" })).toBeDisabled()
  expect(screen.getByRole("button", { name: "减少端口" })).toBeDisabled()
})
