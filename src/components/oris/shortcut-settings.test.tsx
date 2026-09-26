// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { previewSnapshot } from "@/lib/api"
import { ShortcutSettings } from "./shortcut-settings"

const saveSettings = vi.fn()
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({ snapshot: previewSnapshot, saveSettings, pending: new Set() }),
}))
afterEach(() => { cleanup(); vi.clearAllMocks() })

it("preserves Control and system modifiers separately when recording", () => {
  render(<ShortcutSettings />)
  const record = screen.getByRole("button", { name: "录制检查并播报快捷键" })
  fireEvent.click(record)
  fireEvent.keyDown(record, { key: "x", code: "KeyX", ctrlKey: true, metaKey: true, shiftKey: true })
  fireEvent.click(screen.getByRole("button", { name: "保存快捷键" }))
  expect(saveSettings).toHaveBeenCalledWith({
    shortcuts: { check_and_speak: "Control+Super+Shift+X", toggle_mute: null },
  }, "快捷键已保存")
})
