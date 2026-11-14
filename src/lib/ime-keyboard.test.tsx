// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { useState } from "react"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { installImeKeyboardGuard } from "./ime-keyboard"
import {
  Sheet,
  SheetContent,
  SheetTitle,
  SheetDescription,
} from "@/components/ui/sheet"
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogDescription,
} from "@/components/ui/dialog"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
let remove: () => void
beforeEach(() => {
  remove = installImeKeyboardGuard()
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      disconnect() {}
    }
  )
})
afterEach(() => {
  cleanup()
  remove()
  vi.useRealTimers()
})
function Overlay({ kind }: { kind: "sheet" | "dialog" | "popover" }) {
  const [open, setOpen] = useState(true)
  if (kind === "popover")
    return (
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger>Open</PopoverTrigger>
        <PopoverContent>
          <input aria-label="Draft" />
        </PopoverContent>
      </Popover>
    )
  if (kind === "sheet")
    return (
      <Sheet open={open} onOpenChange={setOpen}>
        <SheetContent>
          <SheetTitle>Draft</SheetTitle>
          <SheetDescription>Fixture</SheetDescription>
          <input aria-label="Draft" />
        </SheetContent>
      </Sheet>
    )
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogContent>
        <DialogTitle>Draft</DialogTitle>
        <DialogDescription>Fixture</DialogDescription>
        <input aria-label="Draft" />
      </DialogContent>
    </Dialog>
  )
}
it.each(["sheet", "dialog", "popover"] as const)(
  "keeps %s open while IME cancels and lets the next Escape close",
  (kind) => {
    render(<Overlay kind={kind} />)
    const input = screen.getByRole("textbox", { name: "Draft" })
    input.focus()
    fireEvent.compositionStart(input)
    const event = new KeyboardEvent("keydown", {
      key: "Escape",
      isComposing: true,
      bubbles: true,
      cancelable: true,
    })
    input.dispatchEvent(event)
    expect(event.defaultPrevented).toBe(false)
    expect(screen.getByRole("textbox", { name: "Draft" })).toBeVisible()
    fireEvent.compositionEnd(input)
    fireEvent.keyUp(input, { key: "Escape" })
    fireEvent.keyDown(input, { key: "Escape" })
    expect(screen.queryByRole("textbox", { name: "Draft" })).toBeNull()
  }
)
it("handles WebKit end-before-keydown and keyCode 229 without relying on isComposing", () => {
  const input = document.createElement("textarea")
  document.body.append(input)
  const listener = vi.fn()
  document.addEventListener("keydown", listener)
  fireEvent.compositionStart(input)
  fireEvent.compositionEnd(input)
  fireEvent.keyDown(input, { key: "Escape", isComposing: false })
  expect(listener).not.toHaveBeenCalled()
  fireEvent.keyUp(input, { key: "Escape" })
  fireEvent.keyDown(input, { key: "Escape" })
  expect(listener).toHaveBeenCalledTimes(1)
  fireEvent.keyDown(input, { key: "Enter", keyCode: 229 })
  expect(listener).toHaveBeenCalledTimes(1)
  document.removeEventListener("keydown", listener)
  input.remove()
})
it("blocks implicit form submission from an IME Enter but preserves the next intentional Enter", () => {
  const submit = vi.fn((event: React.FormEvent) => event.preventDefault())
  render(
    <form onSubmit={submit}>
      <input aria-label="Name" />
      <button>Save</button>
    </form>
  )
  const input = screen.getByLabelText("Name")
  const form = input.closest("form")!
  fireEvent.compositionStart(input)
  fireEvent.compositionEnd(input)
  fireEvent.keyDown(input, { key: "Enter" })
  fireEvent.submit(form)
  expect(submit).not.toHaveBeenCalled()
  fireEvent.keyUp(input, { key: "Enter" })
  fireEvent.keyDown(input, { key: "Enter" })
  fireEvent.submit(form)
  expect(submit).toHaveBeenCalledOnce()
})
it("does not retain composition ownership after focus moves to another editor", () => {
  const listener = vi.fn()
  document.addEventListener("keydown", listener)
  render(
    <>
      <input aria-label="One" />
      <input aria-label="Two" />
    </>
  )
  const first = screen.getByLabelText("One"),
    second = screen.getByLabelText("Two")
  first.focus()
  fireEvent.compositionStart(first)
  second.focus()
  fireEvent.keyDown(second, { key: "Escape" })
  expect(listener).toHaveBeenCalledOnce()
  document.removeEventListener("keydown", listener)
})

it("handles a document-targeted Escape for the focused IME editor", () => {
  const listener = vi.fn()
  document.addEventListener("keydown", listener)
  render(<input aria-label="Retargeted" />)
  const input = screen.getByLabelText("Retargeted")
  input.focus()
  fireEvent.compositionStart(input)
  fireEvent.keyDown(document, { key: "Escape" })
  expect(listener).not.toHaveBeenCalled()
  fireEvent.compositionEnd(input)
  fireEvent.keyUp(document, { key: "Escape" })
  fireEvent.keyDown(document, { key: "Escape" })
  expect(listener).toHaveBeenCalledOnce()
  document.removeEventListener("keydown", listener)
})
