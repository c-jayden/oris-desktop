// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { Checkbox } from "./checkbox"
afterEach(cleanup)
it("keeps mixed selection distinct and transitions uncontrolled state correctly", () => {
  render(<Checkbox aria-label="Selection" defaultChecked="indeterminate" />)
  const control = screen.getByRole("checkbox")
  expect(control).toHaveAttribute("aria-checked", "mixed")
  expect(
    control.querySelector('span[data-state="indeterminate"] .lucide-minus')
  ).not.toBeNull()
  fireEvent.click(control)
  expect(control).toHaveAttribute("aria-checked", "true")
  expect(
    control.querySelector('span[data-state="checked"] .lucide-check')
  ).not.toBeNull()
  fireEvent.click(control)
  expect(control).toHaveAttribute("aria-checked", "false")
  expect(control.querySelector("svg")).toBeNull()
})
