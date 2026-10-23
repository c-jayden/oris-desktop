// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { ExpandableBody } from "./expandable-body"
let tall = 800
let observe: () => void = () => {}
const scroll = vi.fn()
beforeEach(() => {
  vi.stubGlobal(
    "matchMedia",
    vi.fn(() => ({ matches: false }))
  )
  vi.spyOn(HTMLElement.prototype, "getClientRects").mockReturnValue([
    {},
  ] as unknown as DOMRectList)
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(
    function (this: HTMLElement) {
      return this.classList.contains("reading-copy") ? tall : 0
    }
  )
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    height: 320,
    top: 0,
    bottom: 320,
  } as DOMRect)
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        observe = callback
      }
      observe() {}
      disconnect() {}
    }
  )
  HTMLElement.prototype.scrollIntoView = scroll
  tall = 800
})
afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
  scroll.mockClear()
})
it("only clips true overflow, hides clipped interactive content, and preserves a collapse anchor", () => {
  render(
    <ExpandableBody
      text={"Long source. ".repeat(200) + "https://example.test"}
      label="Original"
    />
  )
  const expand = screen.getByRole("button", { name: "展开全文" })
  expect(expand).toHaveAttribute("aria-expanded", "false")
  expect(document.querySelector(".reading-copy")).toHaveAttribute("inert")
  fireEvent.click(expand)
  expect(document.querySelector(".reading-copy")).not.toHaveAttribute("inert")
  const buttons = screen.getAllByRole("button", { name: "收起全文" })
  expect(buttons).toHaveLength(2)
  fireEvent.click(buttons[1])
  expect(scroll).toHaveBeenCalledWith({ block: "start", behavior: "auto" })
  expect(screen.getByRole("button", { name: "展开全文" })).toHaveFocus()
})
it("rechecks overflow after appended translation, resize and reflow without resetting expanded state", () => {
  tall = 90
  const { rerender } = render(
    <ExpandableBody text="Short." label="Translation" />
  )
  expect(screen.queryByRole("button")).toBeNull()
  tall = 800
  rerender(
    <ExpandableBody
      text={"Appended translation. ".repeat(80)}
      label="Translation"
    />
  )
  fireEvent.click(screen.getByRole("button", { name: "展开全文" }))
  act(() => observe())
  expect(screen.getAllByRole("button", { name: "收起全文" })).toHaveLength(2)
  tall = 100
  act(() => window.dispatchEvent(new Event("resize")))
  expect(screen.queryByRole("button")).toBeNull()
})
