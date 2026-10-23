// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { Button } from "./button"
beforeEach(() =>
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
)
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it("shows the icon action on focus and follows changing action labels", async () => {
  const view = render(
    <Button size="icon" aria-label="静音">
      <svg />
    </Button>
  )
  fireEvent.focus(screen.getByRole("button", { name: "静音" }))
  expect(await screen.findByRole("tooltip")).toHaveTextContent("静音")
  view.rerender(
    <Button size="icon" aria-label="恢复播报">
      <svg />
    </Button>
  )
  expect(screen.getByRole("tooltip")).toHaveTextContent("恢复播报")
})

it("keeps disabled icon actions inert while their tooltip remains focusable", async () => {
  const clicked = vi.fn()
  const view = render(
    <Button size="icon" aria-label="删除来源" disabled onClick={clicked}>
      <svg />
    </Button>
  )
  const button = screen.getByRole("button", { name: "删除来源" })
  fireEvent.click(button)
  expect(button).toBeDisabled()
  expect(clicked).not.toHaveBeenCalled()
  fireEvent.focus(view.container.querySelector("[data-tooltip-disabled]")!)
  expect(await screen.findByRole("tooltip")).toHaveTextContent("删除来源")
})

it("keeps text actions visible at rest while leaving icon ghost controls quiet", () => {
  render(
    <>
      <Button variant="ghost">查看结果</Button>
      <Button variant="ghost" size="icon" aria-label="关闭">
        <svg />
      </Button>
      <Button variant="destructive">移除</Button>
    </>
  )
  const text = screen.getByRole("button", { name: "查看结果" })
  expect(text).toHaveAttribute("data-variant", "text")
  expect(text.className).toContain("border-primary/20")
  expect(text.className).toContain("bg-primary/5")
  expect(screen.getByRole("button", { name: "关闭" })).toHaveAttribute(
    "data-variant",
    "ghost"
  )
  expect(screen.getByRole("button", { name: "移除" })).toHaveAttribute(
    "data-variant",
    "destructive"
  )
})
