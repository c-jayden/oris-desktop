import { AppLanguageSettings } from "./app-language-settings"
import { setLanguage } from "@/lib/i18n"
// @vitest-environment jsdom
import {
  beforeAll,
  beforeEach,
  afterEach,
  afterAll,
  expect,
  it,
  vi,
} from "vitest"
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import {
  api,
  previewSnapshot,
  type Snapshot,
  type SettingsPatch,
} from "@/lib/api"
import { VoiceSettings } from "./voice-settings"
import { siteEndpoints } from "@/lib/minimax-sites"
let snapshot: Snapshot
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
    snapshot,
    perform,
    pending: new Set(),
    refresh: async () => true,
    saveSettings: api.settings,
  }),
}))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      voices: vi.fn(),
      outputDevices: vi.fn(),
      settings: vi.fn(),
      secret: vi.fn(),
      test: vi.fn(),
      sample: vi.fn(),
      job: vi.fn().mockResolvedValue(undefined),
      pasteIntoKeyField: vi.fn().mockResolvedValue(undefined),
      openExternalLink: vi.fn().mockResolvedValue(undefined),
    },
  }
})
// Test save ordering independently of Radix portal timing; browser acceptance covers native dropdown interaction.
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
          onChange={(event) => onChange(event.target.value)}
        >
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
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
afterAll(() => vi.unstubAllGlobals())
beforeEach(() => {
  setLanguage("zh")
  vi.clearAllMocks()
  vi.mocked(api.settings).mockReset()
  vi.mocked(api.secret).mockReset()
  snapshot = structuredClone(previewSnapshot)
  snapshot.secret_status.minimax = true
  snapshot.secret_origins = { minimax: "env_file", summary: "missing" }
  vi.mocked(api.voices).mockResolvedValue([
    {
      id: "system-fixture",
      name: "清晰声音",
      kind: "system",
      language: "zh",
      description: ["测试音色"],
    },
  ])
  vi.mocked(api.outputDevices).mockResolvedValue([
    { id: "usb", name: "USB 耳机", is_default: false },
  ])
  vi.mocked(api.secret).mockResolvedValue(undefined)
  vi.mocked(api.settings).mockImplementation(async (patch: SettingsPatch) => {
    snapshot.settings = {
      ...snapshot.settings,
      ...patch,
      speech: { ...snapshot.settings.speech, ...patch.speech },
      summary: { ...snapshot.settings.summary, ...patch.summary },
      server: { ...snapshot.settings.server, ...patch.server },
      shortcuts: { ...snapshot.settings.shortcuts, ...patch.shortcuts },
    }
    setLanguage(snapshot.settings.output_language)
    return snapshot.settings
  })
})
afterEach(async () => {
  cleanup()
  await new Promise((resolve) => setTimeout(resolve, 0))
})
async function choose(label: string, option: string) {
  await act(async () => {})
  const control = screen.getByRole("combobox", { name: label })
  await waitFor(() => expect(control).toBeEnabled())
  if (control.tagName === "SELECT") {
    const item = await screen.findByRole("option", { name: option })
    fireEvent.change(control, {
      target: { value: (item as HTMLOptionElement).value },
    })
  } else {
    act(() => control.focus())
    fireEvent.keyDown(control, { key: "ArrowDown" })
    fireEvent.click(await screen.findByRole("option", { name: option }))
  }
}

it("keeps common controls on the page and autosaves narrow selection patches", async () => {
  render(<VoiceSettings />)
  expect(screen.queryByRole("button", { name: "保存声音设置" })).toBeNull()
  expect(screen.queryByLabelText("请求地址")).toBeNull()
  expect(screen.queryByLabelText("音色 ID")).toBeNull()
  expect(api.settings).not.toHaveBeenCalled()
  await choose("输出设备", "USB 耳机")
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ output_device: "usb" })
  )
  await choose("音色", "清晰声音")
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      speech: { voice_id: "system-fixture" },
    })
  )
  expect(snapshot.settings.speech.voice_id).toBe("system-fixture")
  expect(api.test).not.toHaveBeenCalled()
})
it("serializes rapid choices and prevents tests from using an in-flight old value", async () => {
  let finish!: () => void
  vi.mocked(api.settings).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = () => resolve(snapshot.settings)
      })
  )
  render(<VoiceSettings />)
  await choose("输出设备", "USB 耳机")
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(1))
  await choose("输出设备", "跟随系统默认设备")
  expect(api.settings).toHaveBeenCalledTimes(1)
  expect(screen.getByRole("button", { name: "测试连接" })).toBeDisabled()
  finish()
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(2))
  expect(api.settings).toHaveBeenLastCalledWith({ output_device: "default" })
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "测试连接" })).toBeEnabled()
  )
  expect(screen.getByRole("combobox", { name: "输出设备" })).toHaveTextContent(
    "跟随系统默认设备"
  )
})
it("commits keys on blur, retains failed drafts, and never treats blank input as deletion", async () => {
  vi.mocked(api.secret).mockRejectedValueOnce(new Error("保存失败"))
  render(<VoiceSettings />)
  const input = screen.getByLabelText("API Key")
  fireEvent.change(input, { target: { value: " fixture ' $key " } })
  expect(api.secret).not.toHaveBeenCalled()
  expect(screen.getByRole("button", { name: "测试连接" })).toBeDisabled()
  fireEvent.blur(input)
  expect(await screen.findByText(/密钥未保存/)).toBeVisible()
  expect(input).toHaveValue(" fixture ' $key ")
  expect(api.secret).toHaveBeenCalledWith(
    "minimax",
    " fixture ' $key ",
    0,
    siteEndpoints.cn
  )
  fireEvent.click(screen.getByRole("button", { name: "重试" }))
  await waitFor(() => expect(input).toHaveValue(""))
  fireEvent.blur(input)
  expect(api.secret).toHaveBeenCalledTimes(2)
  expect(api.test).not.toHaveBeenCalled()
})
it("cancels parameter drafts and validates dictionary pairs before an explicit save", async () => {
  render(<VoiceSettings />)
  fireEvent.click(screen.getByRole("button", { name: "声音参数" }))
  fireEvent.change(await screen.findByLabelText("模型"), {
    target: { value: "unsaved-model" },
  })
  fireEvent.click(screen.getByRole("button", { name: "取消" }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  expect(api.settings).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "声音参数" }))
  expect(await screen.findByLabelText("模型")).toHaveValue(
    snapshot.settings.speech.model
  )
  fireEvent.click(screen.getByRole("button", { name: "添加词语" }))
  fireEvent.click(screen.getByRole("button", { name: "保存声音参数" }))
  expect(await screen.findByRole("alert")).toHaveTextContent("请填写词语和发音")
  expect(api.settings).not.toHaveBeenCalled()
  fireEvent.change(screen.getByLabelText("词语 2"), {
    target: { value: "品牌" },
  })
  fireEvent.change(screen.getByLabelText("发音 2"), {
    target: { value: "pin2/pai2" },
  })
  fireEvent.change(screen.getByLabelText("请求地址"), {
    target: { value: "https://proxy.example.test/v1/t2a_v2" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存声音参数" }))
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(1))
  expect(api.settings).toHaveBeenCalledWith({
    speech: {
      base_url: "https://proxy.example.test/v1/t2a_v2",
      model: snapshot.settings.speech.model,
      speed: 1.1,
      pitch: -1,
      volume: 1,
      profiles: {
        zh: {
          voice_id: "Chinese (Mandarin)_Gentleman",
          speed: 1.1,
          pitch: -1,
        },
        en: {
          voice_id: "English_Trustworthy_Man",
          speed: 1.0,
          pitch: -1,
        },
      },
      pronunciation_dict: {
        tone: [],
        rules: [
          { word: "ORIS", pronunciation: "Oris", scope: "all" },
          { word: "品牌", pronunciation: "pin2/pai2", scope: "all" },
        ],
      },
    },
  })
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  expect(api.test).not.toHaveBeenCalled()
})
it("retains a failed parameter draft and discards it only through explicit cancellation", async () => {
  vi.mocked(api.settings).mockRejectedValueOnce(new Error("保存失败"))
  render(<VoiceSettings />)
  fireEvent.click(screen.getByRole("button", { name: "声音参数" }))
  fireEvent.change(await screen.findByLabelText("模型"), {
    target: { value: "pending-fixture" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存声音参数" }))
  expect(await screen.findByRole("alert")).toHaveTextContent("保存未完成")
  expect(screen.getByLabelText("模型")).toHaveValue("pending-fixture")
  expect(snapshot.settings.speech.model).not.toBe("pending-fixture")
  fireEvent.click(screen.getByRole("button", { name: "取消" }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  expect(screen.getByRole("button", { name: "测试连接" })).toBeEnabled()
  expect(api.test).not.toHaveBeenCalled()
})
it("reloads account voices after abandoning an unconfirmed key change", async () => {
  vi.mocked(api.secret).mockRejectedValueOnce(new Error("无法确认保存结果"))
  render(<VoiceSettings />)
  await waitFor(() => expect(api.voices).toHaveBeenCalledTimes(1))
  const input = screen.getByLabelText("API Key")
  fireEvent.change(input, { target: { value: "fixture-key" } })
  fireEvent.blur(input)
  await screen.findByText(/密钥未保存/)
  fireEvent.click(screen.getByRole("button", { name: "放弃未保存的更改" }))
  await waitFor(() => expect(api.voices).toHaveBeenCalledTimes(2))
  expect(input).toHaveValue("")
  expect(api.secret).toHaveBeenCalledTimes(1)
})
it("opens audition in the shared right drawer without stacking or automatically playing", async () => {
  render(<VoiceSettings />)
  expect(screen.getByRole("heading", { name: "语音合成服务" })).toBeVisible()
  expect(screen.queryByLabelText("应用语言")).toBeNull()
  expect(screen.queryByLabelText("试听文本")).toBeNull()
  const trigger = screen.getByRole("button", { name: "试听一句话" })
  fireEvent.click(trigger)
  expect(
    await screen.findByRole("dialog", { name: "试听一句话" })
  ).toHaveAttribute("data-side", "right")
  expect(screen.getAllByRole("dialog")).toHaveLength(1)
  expect(api.sample).not.toHaveBeenCalled()
  fireEvent.change(screen.getByLabelText("试听文本"), {
    target: { value: "合成测试文本" },
  })
  fireEvent.click(screen.getByRole("button", { name: "加入试听队列" }))
  await waitFor(() => expect(api.sample).toHaveBeenCalledWith("合成测试文本"))
  fireEvent.keyDown(document.activeElement!, { key: "Escape" })
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  await waitFor(() => expect(trigger).toHaveFocus())
  fireEvent.click(screen.getByRole("button", { name: "声音参数" }))
  expect(await screen.findByRole("dialog", { name: "声音参数" })).toBeVisible()
  expect(screen.getAllByRole("dialog")).toHaveLength(1)
  fireEvent.click(screen.getByRole("button", { name: "取消" }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  fireEvent.click(trigger)
  expect(await screen.findByLabelText("试听文本")).toHaveValue("合成测试文本")
  expect(api.sample).toHaveBeenCalledTimes(1)
})
it("keeps audition disabled when a key change has failed", async () => {
  vi.mocked(api.secret).mockRejectedValueOnce(new Error("保存失败"))
  render(<VoiceSettings />)
  const key = screen.getByLabelText("API Key")
  fireEvent.change(key, { target: { value: "fixture-only" } })
  fireEvent.blur(key)
  await screen.findByText(/密钥未保存/)
  fireEvent.click(screen.getByRole("button", { name: "试听一句话" }))
  await screen.findByRole("dialog", { name: "试听一句话" })
  expect(screen.getByRole("button", { name: "加入试听队列" })).toBeDisabled()
  expect(api.sample).not.toHaveBeenCalled()
})

it("opens only the requested console through the native bridge without changing credentials", async () => {
  render(<VoiceSettings />)
  const link = screen.getByRole("link", {
    name: "MiniMax 控制台（在默认浏览器中打开）",
  })
  expect(link).toHaveAttribute(
    "href",
    "https://platform.minimax.cn/console/keys"
  )
  expect(link).toHaveAttribute("rel", "noopener noreferrer")
  fireEvent.click(link)
  await waitFor(() => expect(api.openExternalLink).toHaveBeenCalledTimes(1))
  expect(api.secret).not.toHaveBeenCalled()
  expect(api.test).not.toHaveBeenCalled()
})

it("saves output language without replacing the saved voice and refreshes compatible choices", async () => {
  vi.mocked(api.voices).mockImplementation(async () =>
    snapshot.settings.output_language === "en"
      ? [
          {
            id: "English_Fixture",
            name: "English voice",
            kind: "system",
            language: "en",
            description: ["English voice"],
          },
        ]
      : [
          {
            id: "system-fixture",
            name: "清晰声音",
            kind: "system",
            language: "zh",
            description: ["中文声音"],
          },
        ]
  )
  const old = snapshot.settings.speech.voice_id
  render(
    <>
      <AppLanguageSettings />
      <VoiceSettings />
    </>
  )
  await choose("应用语言", "English")
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ output_language: "en" })
  )
  await waitFor(() => expect(api.voices).toHaveBeenCalledTimes(2))
  expect(snapshot.settings.speech.voice_id).toBe(old)
  expect(screen.getByText(/current voice is not listed/)).toBeInTheDocument()
  await choose("Voice", "English voice")
  expect(snapshot.settings.speech.voice_id).toBe("English_Fixture")
  expect(api.test).not.toHaveBeenCalled()
  expect(api.sample).not.toHaveBeenCalled()
})

it("retains a failed language choice for retry without loading an unsaved language", async () => {
  vi.mocked(api.settings).mockRejectedValueOnce(new Error("disk unavailable"))
  render(
    <>
      <AppLanguageSettings />
      <VoiceSettings />
    </>
  )
  await choose("应用语言", "English")
  await screen.findByText(/语言未保存/)
  expect(snapshot.settings.output_language).toBe("zh")
  expect(api.voices).toHaveBeenCalledTimes(1)
  fireEvent.click(screen.getByRole("button", { name: "重试" }))
  await waitFor(() => expect(snapshot.settings.output_language).toBe("en"))
})

it("pins a typed key to its opening revision and adopts refreshed metadata only after discard", async () => {
  snapshot.secret_revisions = { minimax: 7, summary: 1 }
  const view = render(<VoiceSettings />)
  const input = screen.getByLabelText("API Key")
  fireEvent.change(input, { target: { value: "local-fixture-draft" } })
  snapshot = { ...snapshot, secret_revisions: { minimax: 9, summary: 1 } }
  view.rerender(<VoiceSettings />)
  vi.mocked(api.secret).mockRejectedValueOnce(
    new Error("configuration_conflict: Changed")
  )
  fireEvent.blur(input)
  expect(await screen.findByText(/密钥未保存/)).toBeVisible()
  expect(input).toHaveValue("local-fixture-draft")
  expect(api.secret).toHaveBeenCalledWith(
    "minimax",
    "local-fixture-draft",
    7,
    siteEndpoints.cn
  )
  fireEvent.click(screen.getByRole("button", { name: "放弃未保存的更改" }))
  fireEvent.change(input, { target: { value: "reviewed-fixture-draft" } })
  fireEvent.blur(input)
  await waitFor(() =>
    expect(api.secret).toHaveBeenLastCalledWith(
      "minimax",
      "reviewed-fixture-draft",
      9,
      siteEndpoints.cn
    )
  )
})
it("chains rapid key drafts from its own confirmed revision without adopting another window", async () => {
  snapshot.secret_revisions = { minimax: 7, summary: 1 }
  let finish!: (value: {
    configured: boolean
    origin: string
    revision: number
  }) => void
  vi.mocked(api.secret).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  render(<VoiceSettings />)
  const input = screen.getByLabelText("API Key")
  fireEvent.change(input, { target: { value: "first-fixture" } })
  fireEvent.blur(input)
  await waitFor(() =>
    expect(api.secret).toHaveBeenCalledWith(
      "minimax",
      "first-fixture",
      7,
      siteEndpoints.cn
    )
  )
  fireEvent.change(input, { target: { value: "second-fixture" } })
  fireEvent.blur(input)
  finish({ configured: true, origin: "env_file", revision: 8 })
  await waitFor(() =>
    expect(api.secret).toHaveBeenLastCalledWith(
      "minimax",
      "second-fixture",
      8,
      siteEndpoints.cn
    )
  )
  await waitFor(() => expect(input).toHaveValue(""))
})

it("saves the macOS media ducking preference", async () => {
  snapshot.capabilities = { platform: "macos" }
  render(<VoiceSettings />)
  const toggle = screen.getByRole("switch", { name: "播报时降低其他媒体音量" })
  expect(toggle).not.toBeChecked()
  fireEvent.click(toggle)
  expect(api.settings).toHaveBeenCalledWith({ duck_other_audio: true })
})

it("stages the international account without sending the active key or changing the active endpoint", async () => {
  render(<VoiceSettings guided onContinue={() => {}} />)
  fireEvent.click(screen.getByRole("button", { name: "国际站" }))
  expect(screen.getByLabelText("API Key")).toHaveValue("")
  expect(screen.getByText("试听会消耗 MiniMax 语音用量。")).toBeVisible()
  expect(screen.getByRole("link", { name: /MiniMax 控制台/ })).toHaveAttribute(
    "href",
    "https://platform.minimax.io/console/keys"
  )
  expect(screen.getByRole("button", { name: "播放试听" })).toBeDisabled()
  expect(screen.getByRole("button", { name: "跳过试听" })).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "国内站" }))
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "国内站" })).toHaveAttribute(
      "aria-pressed",
      "true"
    )
  )
  expect(api.secret).not.toHaveBeenCalled()
  expect(api.settings).not.toHaveBeenCalled()
  expect(api.test).not.toHaveBeenCalled()
})

it.each([true, false])(
  "only activates the staged endpoint after its connection test (success=%s)",
  async (success) => {
    snapshot.settings_revision = 42
    snapshot.minimax_credentials = {
      minimax_global: { origin: "missing", configured: false, revision: 3 },
    }
    vi.mocked(api.secret).mockResolvedValueOnce({
      configured: true,
      origin: "env_file",
      revision: 4,
      settings_revision: 43,
    })
    if (success) vi.mocked(api.test).mockResolvedValueOnce("MP3")
    else vi.mocked(api.test).mockRejectedValueOnce(new Error("invalid key"))
    render(<VoiceSettings guided />)
    fireEvent.click(screen.getByRole("button", { name: "国际站" }))
    fireEvent.change(screen.getByLabelText("API Key"), {
      target: { value: "fixture-only" },
    })
    fireEvent.click(screen.getByRole("button", { name: "播放试听" }))
    await waitFor(() =>
      expect(api.test).toHaveBeenCalledWith(
        "voice_preview_global",
        expect.any(String)
      )
    )
    expect(api.secret).toHaveBeenCalledWith(
      "minimax_global",
      "fixture-only",
      3,
      siteEndpoints.global
    )
    if (success)
      await waitFor(() =>
        expect(api.settings).toHaveBeenCalledWith(
          {
            speech: {
              base_url: "https://api.minimax.io/v1/t2a_v2",
              original_endpoint: "https://api.minimaxi.com/v1/t2a_v2",
            },
          },
          42
        )
      )
    else expect(api.settings).not.toHaveBeenCalled()
  }
)

it("saves a pasted international key independently without testing or activating it", async () => {
  const previous = Object.getOwnPropertyDescriptor(navigator, "clipboard")
  const readText = vi.fn().mockResolvedValue("fixture-paste-key")
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { readText },
  })
  try {
    render(<VoiceSettings guided />)
    fireEvent.click(screen.getByRole("button", { name: "国际站" }))
    expect(readText).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole("button", { name: "粘贴" }))
    await waitFor(() =>
      expect(api.secret).toHaveBeenCalledWith(
        "minimax_global",
        "fixture-paste-key",
        0,
        siteEndpoints.global
      )
    )
    expect(api.settings).not.toHaveBeenCalled()
    expect(api.test).not.toHaveBeenCalled()
  } finally {
    if (previous) Object.defineProperty(navigator, "clipboard", previous)
    else Reflect.deleteProperty(navigator, "clipboard")
  }
})

it("switches directly to a verified international account without a provider request", async () => {
  snapshot.minimax_credentials = {
    minimax_global: {
      configured: true,
      verified: true,
      origin: "env_file",
      revision: 4,
    },
  }
  render(<VoiceSettings guided />)
  fireEvent.click(screen.getByRole("button", { name: "国际站" }))
  await waitFor(() => expect(api.settings).toHaveBeenCalledOnce())
  expect(api.test).not.toHaveBeenCalled()
  expect(api.sample).not.toHaveBeenCalled()
  expect(api.secret).not.toHaveBeenCalled()
})

it("uses native Paste on macOS and saves the text delivered to the focused field", async () => {
  snapshot.capabilities = { platform: "macos" }
  render(<VoiceSettings guided />)
  fireEvent.click(screen.getByRole("button", { name: "国际站" }))
  const field = screen.getByLabelText("API Key")
  fireEvent.click(screen.getByRole("button", { name: "粘贴" }))
  expect(api.pasteIntoKeyField).toHaveBeenCalledOnce()
  expect(field).toHaveFocus()
  fireEvent.paste(field, {
    clipboardData: { getData: () => "fixture-native-key" },
  })
  await waitFor(() =>
    expect(api.secret).toHaveBeenCalledWith(
      "minimax_global",
      "fixture-native-key",
      0,
      siteEndpoints.global
    )
  )
  await waitFor(() => expect(field).toHaveValue(""))
  expect(field).toHaveAttribute("type", "password")
  expect(screen.queryByText("按回车保存")).toBeNull()
  expect(api.test).not.toHaveBeenCalled()
})

it("plays directly even when an earlier sample is still queued", async () => {
  snapshot.onboarding = {
    voice_tested: true,
    mail_tested: {},
    sample_completed: false,
    sample_job_id: "old-preview",
  }
  snapshot.jobs = [
    { id: "old-preview", status: "queued" } as Snapshot["jobs"][number],
  ]
  render(<VoiceSettings guided />)
  const play = screen.getByRole("button", { name: "播放试听" })
  expect(play).toBeEnabled()
  expect(screen.queryByText("这次试听")).toBeNull()
  fireEvent.click(play)
  await waitFor(() =>
    expect(api.test).toHaveBeenCalledWith(
      "voice_preview_active",
      expect.any(String)
    )
  )
  expect(api.job).toHaveBeenCalledWith("old-preview", "skip")
  expect(api.sample).not.toHaveBeenCalled()
})

it("uses the general language for voice selection and saves the headphone guard", async () => {
  vi.mocked(api.voices).mockResolvedValue([
    {
      id: "system-fixture",
      name: "清晰声音",
      kind: "system",
      language: "zh",
      description: ["测试音色"],
    },
    {
      id: "English_Calm",
      name: "Calm English",
      kind: "system",
      language: "en",
      description: [],
    },
  ])
  snapshot.settings.output_language = "en"
  snapshot.settings.speech.voice_id = "English_Trustworthy_Man"
  render(<VoiceSettings />)
  expect(screen.queryByRole("group", { name: "播报语言档位" })).toBeNull()
  await choose("音色", "Calm English")
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      speech: { voice_id: "English_Calm" },
    })
  )
  fireEvent.click(
    screen.getByLabelText(
      /仅在接入耳机或外接音频时自动播报|headphones or external audio/i
    )
  )
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({ require_headphones: true })
  )
})

it("saves caption display mode and switches to OpenAI-compatible TTS with optional summary key reuse", async () => {
  const view = render(<VoiceSettings />)
  await choose("字幕显示模式", "静音、会议或语音不可用时显示纯字幕")
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      caption_mode: "when_muted_or_unavailable",
    })
  )
  fireEvent.click(screen.getByRole("button", { name: "OpenAI 兼容" }))
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith({
      speech: { provider: "openai" },
    })
  )
  snapshot.settings.speech.provider = "openai"
  view.rerender(<VoiceSettings />)
  expect(
    await screen.findByLabelText("复用 AI 摘要的接口与密钥")
  ).toBeInTheDocument()
  fireEvent.click(screen.getByLabelText("复用 AI 摘要的接口与密钥"))
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith(
      expect.objectContaining({
        speech: expect.objectContaining({
          openai: expect.objectContaining({
            reuse_summary_credentials: true,
          }),
        }),
      })
    )
  )
})

it("autosaves the OpenAI model before an audible preview", async () => {
  snapshot.settings.speech.provider = "openai"
  snapshot.secret_status.tts_openai = true
  render(<VoiceSettings />)
  const model = screen.getByLabelText("模型")
  fireEvent.change(model, { target: { value: "tts-1" } })
  fireEvent.blur(model)
  fireEvent.click(screen.getByRole("button", { name: "播放试听" }))
  await waitFor(() =>
    expect(api.test).toHaveBeenCalledWith(
      "voice_preview_active",
      expect.any(String)
    )
  )
  expect(api.settings).toHaveBeenCalledWith({
    speech: { openai: { model: "tts-1" } },
  })
  expect(
    screen.queryByRole("button", { name: "保存 OpenAI 语音设置" })
  ).toBeNull()
})

it.each([
  {
    original: siteEndpoints.global,
    active: siteEndpoints.cn,
    slot: "minimax_cn",
  },
  {
    original: siteEndpoints.cn,
    active: siteEndpoints.global,
    slot: "minimax_global",
  },
  {
    original: siteEndpoints.cn,
    active: "https://proxy.example.test:8443/private/voice",
    slot: "minimax_custom",
  },
  {
    original: "https://original.example.test/private/path",
    active: "https://original.example.test/private/path",
    slot: "minimax",
  },
])(
  "re-enters an unbound key for active slot $slot at its displayed destination",
  async ({ original, active, slot }) => {
    snapshot.settings.speech.original_endpoint = original
    snapshot.settings.speech.base_url = active
    snapshot.secret_revisions = { minimax: 3, summary: 0 }
    const destination = new URL(active).origin
    snapshot.minimax_credentials = {
      [slot]: {
        configured: false,
        origin: "env_file",
        revision: 7,
        destination_origin: destination,
      },
    }
    render(<VoiceSettings />)
    expect(
      screen.getByText(`请提供用于 ${destination} 的 API Key。`)
    ).toBeVisible()
    expect(screen.queryByText(/private\/voice|private\/path/)).toBeNull()
    if (active.includes("/private/"))
      expect(screen.queryByRole("link", { name: /MiniMax 控制台/ })).toBeNull()
    expect(api.voices).not.toHaveBeenCalled()
    expect(screen.getByRole("button", { name: "测试连接" })).toBeDisabled()
    const input = screen.getByLabelText("API Key")
    expect(input).toHaveValue("")
    fireEvent.change(input, { target: { value: "typed-fixture" } })
    fireEvent.blur(input)
    await waitFor(() =>
      expect(api.secret).toHaveBeenCalledWith(slot, "typed-fixture", 7, active)
    )
    expect(screen.queryByText("typed-fixture")).toBeNull()
  }
)

it.each([
  { option: "国内站", slot: "minimax_cn", endpoint: siteEndpoints.cn },
  {
    option: "自定义",
    slot: "minimax",
    endpoint: "https://original.example.test/custom/path",
  },
])(
  "writes a candidate key to $slot when selecting $option",
  async ({ option, slot, endpoint }) => {
    snapshot.settings.speech.original_endpoint =
      "https://original.example.test/custom/path"
    snapshot.settings.speech.base_url = siteEndpoints.global
    snapshot.minimax_credentials = {
      [slot]: {
        configured: false,
        verified: true,
        origin: "env_file",
        revision: 5,
        destination_origin: new URL(endpoint).origin,
      },
    }
    render(<VoiceSettings guided />)
    fireEvent.click(screen.getByRole("button", { name: option }))
    expect(
      screen.getByText(`请提供用于 ${new URL(endpoint).origin} 的 API Key。`)
    ).toBeVisible()
    expect(screen.getByRole("button", { name: "播放试听" })).toBeDisabled()
    expect(api.settings).not.toHaveBeenCalled()
    const input = screen.getByLabelText("API Key")
    fireEvent.change(input, { target: { value: "candidate-fixture" } })
    fireEvent.blur(input)
    await waitFor(() =>
      expect(api.secret).toHaveBeenCalledWith(
        slot,
        "candidate-fixture",
        5,
        endpoint
      )
    )
  }
)
