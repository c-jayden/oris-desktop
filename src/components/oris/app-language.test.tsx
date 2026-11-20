// @vitest-environment jsdom
import { afterEach, beforeAll, expect, it, vi } from "vitest"
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { setLanguage } from "@/lib/i18n"
import { AppLanguageSettings } from "./app-language-settings"
import { VoiceSettings } from "./voice-settings"
import { WorkspaceProvider } from "@/lib/workspace"
import { api, previewSnapshot } from "@/lib/api"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      settings: vi.fn(),
      onChanged: vi.fn(async () => () => {}),
      voices: vi.fn(async () => []),
      outputDevices: vi.fn(async () => []),
      sample: vi.fn(),
    },
  }
})
vi.mock("./form-controls", async (original) => {
  const actual = await original<typeof import("./form-controls")>()
  return {
    ...actual,
    ChoiceField: ({
      label,
      value,
      options,
      onChange,
      disabled,
    }: {
      label: string
      value: string
      options: { value: string; label: string }[]
      onChange: (value: string) => void
      disabled?: boolean
    }) => (
      <label>
        {label}
        <select
          aria-label={label}
          value={value}
          disabled={disabled}
          onChange={(e) => onChange(e.target.value)}
        >
          {options.map((o) => (
            <option key={o.value} value={o.value}>
              {o.label}
            </option>
          ))}
        </select>
      </label>
    ),
  }
})
beforeAll(() => {
  Element.prototype.scrollIntoView = vi.fn()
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
  setLanguage("zh")
  vi.clearAllMocks()
})
it("switches the interface after saving and retains an edited audition draft", async () => {
  const saved = structuredClone(previewSnapshot)
  vi.mocked(api.snapshot).mockImplementation(async () => structuredClone(saved))
  vi.mocked(api.settings).mockImplementation(async (patch) => {
    saved.settings.output_language =
      patch.output_language ?? saved.settings.output_language
    return saved.settings
  })
  render(
    <WorkspaceProvider>
      <AppLanguageSettings />
      <VoiceSettings />
    </WorkspaceProvider>
  )
  await waitFor(() => expect(api.snapshot).toHaveBeenCalled())
  fireEvent.click(screen.getByRole("button", { name: "试听一句话" }))
  fireEvent.change(screen.getByRole("textbox", { name: "试听文本" }), {
    target: { value: "用户草稿 stays unchanged" },
  })
  fireEvent.click(screen.getByRole("button", { name: "关闭试听" }))
  await act(async () =>
    fireEvent.change(screen.getByRole("combobox", { name: "应用语言" }), {
      target: { value: "en" },
    })
  )
  await screen.findByRole("combobox", { name: "App language" })
  expect(saved.settings.output_language).toBe("en")
  expect(document.documentElement.lang).toBe("en")
  fireEvent.click(screen.getByRole("button", { name: "Try a voice preview" }))
  expect(screen.getByRole("textbox", { name: "Preview text" })).toHaveValue(
    "用户草稿 stays unchanged"
  )
  expect(api.sample).not.toHaveBeenCalled()
})
