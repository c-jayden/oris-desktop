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
import { api, previewSnapshot } from "@/lib/api"
import { ShortcutSettings } from "./shortcut-settings"
const perform = vi.fn(async (_key: string, task: () => Promise<unknown>) => {
  try {
    await task()
    return true
  } catch {
    return false
  }
})
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot: previewSnapshot,
    perform,
    pending: new Set(),
  }),
}))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      settings: vi.fn().mockResolvedValue(actual.previewSnapshot.settings),
    },
  }
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  previewSnapshot.settings.shortcuts = {
    check_and_speak: null,
    toggle_mute: null,
    toggle_pause: null,
    skip_current: null,
    replay_last: null,
  }
})
it("immediately saves only the recorded field and keeps modifier identity", async () => {
  render(<ShortcutSettings />)
  const record = screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
  fireEvent.click(record)
  fireEvent.keyDown(record, {
    key: "x",
    code: "KeyX",
    ctrlKey: true,
    metaKey: true,
    shiftKey: true,
  })
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      shortcuts: { check_and_speak: "Control+Super+Shift+X" },
    })
  )
  expect(screen.queryByRole("button", { name: "保存快捷键" })).toBeNull()
})
it("keeps the committed binding on cancel and registration failure; clear does not start recording", async () => {
  previewSnapshot.settings.shortcuts = {
    check_and_speak: "Control+O",
    toggle_mute: "Alt+M",
  }
  vi.mocked(api.settings).mockRejectedValueOnce(new Error("已被占用"))
  render(<ShortcutSettings />)
  const record = screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
  fireEvent.click(record)
  fireEvent.keyDown(record, { key: "Escape", code: "Escape" })
  expect(api.settings).not.toHaveBeenCalled()
  expect(record).toHaveTextContent("Control+O")
  fireEvent.click(record)
  fireEvent.keyDown(record, { key: "k", code: "KeyK", ctrlKey: true })
  expect(await screen.findByText("已被占用")).toBeVisible()
  expect(record).toHaveTextContent("Control+O")
  fireEvent.click(screen.getByRole("button", { name: "清除检查并播报快捷键" }))
  await waitFor(() =>
    expect(api.settings).toHaveBeenLastCalledWith({
      shortcuts: { check_and_speak: null },
    })
  )
  expect(record).not.toHaveTextContent("请按组合键")
})
it("focuses capture on click and records from the actual focused element", async () => {
  render(<ShortcutSettings />)
  const record = screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
  fireEvent.click(record)
  expect(document.activeElement).toBe(record)
  fireEvent.keyDown(document.activeElement!, {
    key: "k",
    code: "KeyK",
    ctrlKey: true,
    shiftKey: true,
  })
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      shortcuts: { check_and_speak: "Control+Shift+K" },
    })
  )
})
it("cancels before a parent Escape handler and stops capture on blur", () => {
  previewSnapshot.settings.shortcuts.check_and_speak = "Control+O"
  const parent = vi.fn()
  document.addEventListener("keydown", parent, true)
  render(<ShortcutSettings />)
  const record = screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
  fireEvent.click(record)
  fireEvent.keyDown(document.activeElement!, { key: "Escape", code: "Escape" })
  expect(parent).not.toHaveBeenCalled()
  expect(record).toHaveTextContent("Control+O")
  expect(api.settings).not.toHaveBeenCalled()
  fireEvent.click(record)
  fireEvent.blur(record)
  fireEvent.keyDown(record, { key: "k", code: "KeyK", ctrlKey: true })
  expect(api.settings).not.toHaveBeenCalled()
  document.removeEventListener("keydown", parent, true)
})
it.each([
  ["MacIntel", "⌃、⌘ 或 ⌥"],
  ["Win32", "Ctrl 或 Alt"],
])("uses platform-specific guidance for %s", (platform, hint) => {
  const original = Object.getOwnPropertyDescriptor(navigator, "platform")
  Object.defineProperty(navigator, "platform", {
    configurable: true,
    value: platform,
  })
  previewSnapshot.settings.shortcuts.check_and_speak = "Alt+Shift+W"
  render(<ShortcutSettings />)
  expect(screen.getByText(new RegExp(hint))).toBeVisible()
  expect(
    screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
  ).toHaveTextContent(platform === "MacIntel" ? "⌥⇧W" : "Alt+Shift+W")
  if (original) Object.defineProperty(navigator, "platform", original)
  else Reflect.deleteProperty(navigator, "platform")
})
it("rejects a duplicate binding without replacing either saved action", () => {
  previewSnapshot.settings.shortcuts = {
    check_and_speak: "Control+O",
    toggle_mute: "Alt+M",
  }
  render(<ShortcutSettings />)
  const record = screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
  fireEvent.click(record)
  fireEvent.keyDown(document.activeElement!, {
    key: "m",
    code: "KeyM",
    altKey: true,
  })
  expect(screen.getByText("两个操作不能使用相同的快捷键。")).toBeVisible()
  expect(record).toHaveTextContent("Control+O")
  expect(api.settings).not.toHaveBeenCalled()
})

it("renders existing and newly saved Mac bindings as symbols without changing registration values", async () => {
  const original = Object.getOwnPropertyDescriptor(navigator, "platform")
  Object.defineProperty(navigator, "platform", {
    configurable: true,
    value: "MacIntel",
  })
  try {
    previewSnapshot.settings.shortcuts.check_and_speak =
      "Control+Super+Alt+Shift+K"
    const view = render(<ShortcutSettings />)
    const record = screen.getByRole("button", { name: /^录入检查并播报快捷键/ })
    expect(record).toHaveTextContent("⌃⌘⌥⇧K")
    expect(record).toHaveAccessibleName(
      "录入检查并播报快捷键，当前 Control + Command + Option + Shift + K"
    )
    fireEvent.click(record)
    fireEvent.keyDown(document.activeElement!, {
      key: "∑",
      code: "KeyW",
      altKey: true,
      shiftKey: true,
    })
    await waitFor(() =>
      expect(api.settings).toHaveBeenCalledWith({
        shortcuts: { check_and_speak: "Alt+Shift+W" },
      })
    )
    previewSnapshot.settings.shortcuts.check_and_speak = "Alt+Shift+W"
    view.rerender(<ShortcutSettings />)
    expect(record).toHaveTextContent("⌥⇧W")
    expect(record).toHaveAccessibleName(
      "录入检查并播报快捷键，当前 Option + Shift + W"
    )
    fireEvent.click(record)
    fireEvent.keyDown(document.activeElement!, {
      key: "Escape",
      code: "Escape",
    })
    expect(record).toHaveTextContent("⌥⇧W")
    expect(api.settings).toHaveBeenCalledTimes(1)
  } finally {
    if (original) Object.defineProperty(navigator, "platform", original)
    else Reflect.deleteProperty(navigator, "platform")
  }
})

it("records skip, pause and replay shortcuts independently", async () => {
  render(<ShortcutSettings />)
  const skip = screen.getByRole("button", { name: /^录入跳过当前播报快捷键/ })
  fireEvent.click(skip)
  fireEvent.keyDown(skip, {
    key: "ArrowRight",
    code: "ArrowRight",
    ctrlKey: true,
    altKey: true,
  })
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      shortcuts: { skip_current: "Control+Alt+Right" },
    })
  )
})
