// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { ThemeProvider, useTheme } from "./theme-provider"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "./ui/tooltip"
let systemDark = false
const listeners = new Set<() => void>()
beforeEach(() => {
  localStorage.clear()
  systemDark = false
  listeners.clear()
  vi.stubGlobal("matchMedia", () => ({
    get matches() {
      return systemDark
    },
    addEventListener: (_event: string, callback: () => void) =>
      listeners.add(callback),
    removeEventListener: (_event: string, callback: () => void) =>
      listeners.delete(callback),
  }))
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
  document.documentElement.classList.remove("dark")
})
function Controls() {
  const { setTheme } = useTheme()
  return (
    <>
      {(["light", "dark", "system"] as const).map((theme) => (
        <button key={theme} onClick={() => setTheme(theme)}>
          {theme}
        </button>
      ))}
    </>
  )
}
function Fixture() {
  return (
    <ThemeProvider>
      <div data-testid="theme-scope">
        <Controls />
        <TooltipProvider>
          <Tooltip open>
            <TooltipTrigger asChild>
              <button>Help</button>
            </TooltipTrigger>
            <TooltipContent>Theme-aware help</TooltipContent>
          </Tooltip>
        </TooltipProvider>
      </div>
    </ThemeProvider>
  )
}
it("applies explicit runtime themes above body-mounted tooltip portals", () => {
  render(<Fixture />)
  const content = document.querySelector('[data-slot="tooltip-content"]')!
  expect(content.closest('[data-testid="theme-scope"]')).toBeNull()
  expect(content).toHaveClass(
    "bg-popover",
    "text-popover-foreground",
    "border-border"
  )
  expect(content.querySelector('[data-slot="tooltip-arrow"]')).toHaveClass(
    "fill-popover",
    "stroke-border"
  )
  expect(document.documentElement).not.toHaveClass("dark")
  fireEvent.click(screen.getByRole("button", { name: "dark" }))
  expect(document.documentElement).toHaveClass("dark")
  fireEvent.click(screen.getByRole("button", { name: "light" }))
  expect(document.documentElement).not.toHaveClass("dark")
})
it("follows OS changes only in system mode while the tooltip remains mounted", () => {
  render(<Fixture />)
  act(() => {
    systemDark = true
    listeners.forEach((listener) => listener())
  })
  expect(document.documentElement).toHaveClass("dark")
  fireEvent.click(screen.getByRole("button", { name: "light" }))
  act(() => {
    listeners.forEach((listener) => listener())
  })
  expect(document.documentElement).not.toHaveClass("dark")
  fireEvent.click(screen.getByRole("button", { name: "system" }))
  expect(document.documentElement).toHaveClass("dark")
  act(() => {
    systemDark = false
    listeners.forEach((listener) => listener())
  })
  expect(document.documentElement).not.toHaveClass("dark")
  expect(document.querySelector('[data-slot="tooltip-content"]')).not.toBeNull()
})
