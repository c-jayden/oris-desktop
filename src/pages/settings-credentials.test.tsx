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
import { api, previewSnapshot, type Snapshot } from "@/lib/api"
import { SettingsPage } from "./settings"

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
}

const successMessages: string[] = []
let snapshot: Snapshot = { ...previewSnapshot }
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot,
    pending: new Set(),
    confirm: vi.fn(),
    saveSettings: vi.fn(),
    perform: async (
      _key: string,
      task: () => Promise<unknown>,
      success?: string
    ) => {
      try {
        await task()
        if (success) successMessages.push(success)
        return true
      } catch {
        return false
      }
    },
  }),
}))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      test: vi
        .fn()
        .mockResolvedValue(
          "Summary provider returned a valid summary with its source ID"
        ),
      removeSecret: vi.fn(),
      settings: vi.fn().mockResolvedValue({}),
      secret: vi.fn().mockResolvedValue(undefined),
    },
  }
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  successMessages.length = 0
})

it("preserves literal credential input, clears it after success and leaves blank credentials unchanged", async () => {
  snapshot = {
    ...previewSnapshot,
    secret_status: { minimax: true, summary: false },
    secret_origins: { minimax: "env_file", summary: "missing" },
  }
  render(<SettingsPage initialSection="voice" />)
  const input = screen.getByLabelText("API Key")
  expect(input).toHaveValue("")
  expect(input).toBeEnabled()
  fireEvent.change(input, {
    target: { value: " fixture ' quote $value \\ key " },
  })
  fireEvent.blur(input)
  await waitFor(() =>
    expect(api.secret).toHaveBeenCalledWith(
      "minimax",
      " fixture ' quote $value \\ key ",
      0,
      previewSnapshot.settings.speech.base_url
    )
  )
  await waitFor(() => expect(input).toHaveValue(""))
  fireEvent.blur(input)
  expect(api.settings).not.toHaveBeenCalled()
  expect(api.secret).toHaveBeenCalledTimes(1)
})

it("shows process credentials as read-only without revealing their value", () => {
  snapshot = {
    ...previewSnapshot,
    secret_status: { minimax: true, summary: false },
    secret_origins: { minimax: "process_env", summary: "missing" },
  }
  render(<SettingsPage initialSection="voice" />)
  expect(screen.getByLabelText("API Key")).toBeDisabled()
  expect(screen.getByLabelText("API Key")).toHaveValue("")
  expect(screen.getByText(/由外部配置管理/)).toBeVisible()
})

it("keeps summary settings concise without removing credentials or testing unsaved drafts", async () => {
  snapshot = {
    ...previewSnapshot,
    secret_status: { minimax: false, summary: true },
    secret_origins: { minimax: "missing", summary: "env_file" },
    settings: {
      ...previewSnapshot.settings,
      summary: {
        base_url: "https://saved.example.test/v1",
        model: "saved-model",
      },
    },
  }
  const { container } = render(<SettingsPage initialSection="summary" />)
  expect(screen.getByRole("button", { name: "保存设置" })).toBeVisible()
  expect(screen.queryByRole("button", { name: "移除保存的密钥" })).toBeNull()
  expect(container.textContent).not.toMatch(/\.env|config\.toml|环境变量/)
  expect(screen.getByLabelText("API Key")).toHaveAttribute(
    "placeholder",
    "已配置，留空保留现有密钥"
  )
  fireEvent.change(screen.getByLabelText("模型"), {
    target: { value: "unsaved-model" },
  })
  fireEvent.click(screen.getByRole("button", { name: /^测试配置$/ }))
  await waitFor(() => expect(api.test).toHaveBeenCalledWith("summary"))
  expect(api.settings).not.toHaveBeenCalled()
  expect(api.secret).not.toHaveBeenCalled()
  expect(api.removeSecret).not.toHaveBeenCalled()
  expect(successMessages).toContain("配置测试成功")
})

it.each(["env_file", "keychain", "windows_dpapi"])(
  "keeps saved voice credentials editable without a removal entry for %s",
  (origin) => {
    snapshot = {
      ...previewSnapshot,
      secret_status: { minimax: true, summary: false },
      secret_origins: { minimax: origin, summary: "missing" },
    }
    render(<SettingsPage initialSection="voice" />)
    expect(screen.queryByRole("button", { name: "移除保存的密钥" })).toBeNull()
    expect(screen.getByLabelText("API Key")).toBeEnabled()
    expect(screen.getByRole("button", { name: "测试连接" })).toBeVisible()
    expect(api.removeSecret).not.toHaveBeenCalled()
    expect(api.secret).not.toHaveBeenCalled()
  }
)

it("keeps the edited summary draft bound to the revision from which it was opened", async () => {
  snapshot = {
    ...previewSnapshot,
    settings_revision: 4,
    settings: {
      ...previewSnapshot.settings,
      summary: { base_url: "https://fixture.test/v1", model: "opened-model" },
    },
  }
  const view = render(<SettingsPage initialSection="summary" />)
  fireEvent.change(screen.getByLabelText("模型"), {
    target: { value: "draft-model" },
  })
  snapshot = {
    ...snapshot,
    settings_revision: 5,
    settings: {
      ...snapshot.settings,
      summary: { ...snapshot.settings.summary, model: "changed-elsewhere" },
    },
  }
  view.rerender(<SettingsPage initialSection="summary" />)
  fireEvent.click(screen.getByRole("button", { name: "保存设置" }))
  await waitFor(() =>
    expect(api.settings).toHaveBeenCalledWith(
      { summary: expect.objectContaining({ model: "draft-model" }) },
      4
    )
  )
})

it("keeps a summary key draft bound to the credential version from its first input", async () => {
  snapshot = {
    ...previewSnapshot,
    settings_revision: 4,
    secret_revisions: { minimax: 1, summary: 7 },
    settings: {
      ...previewSnapshot.settings,
      summary: { base_url: "https://fixture.test/v1", model: "fixture-model" },
    },
  }
  const view = render(<SettingsPage initialSection="summary" />)
  const input = screen.getByLabelText("API Key")
  fireEvent.change(input, { target: { value: "summary-fixture-draft" } })
  snapshot = { ...snapshot, secret_revisions: { minimax: 1, summary: 9 } }
  view.rerender(<SettingsPage initialSection="summary" />)
  vi.mocked(api.secret).mockRejectedValueOnce(
    new Error("configuration_conflict: Changed")
  )
  fireEvent.click(screen.getByRole("button", { name: "保存设置" }))
  await waitFor(() =>
    expect(api.secret).toHaveBeenCalledWith(
      "summary",
      "summary-fixture-draft",
      7,
      "https://fixture.test/v1"
    )
  )
  expect(input).toHaveValue("summary-fixture-draft")
})

it("syncs summary draftRevision with settings_revision returned after binding a new API key", async () => {
  snapshot = {
    ...previewSnapshot,
    settings_revision: 4,
    secret_revisions: { minimax: 1, summary: 0 },
    settings: {
      ...previewSnapshot.settings,
      summary: { base_url: "https://fixture.test/v1", model: "fixture-model" },
    },
  }
  vi.mocked(api.secret).mockResolvedValueOnce({
    configured: true,
    origin: "env_file",
    revision: 1,
    settings_revision: 6,
  })
  render(<SettingsPage initialSection="summary" />)
  fireEvent.change(screen.getByLabelText("API Key"), {
    target: { value: "first-time-secret" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存设置" }))
  await waitFor(() => expect(api.secret).toHaveBeenCalledTimes(1))

  fireEvent.change(screen.getByLabelText("模型"), {
    target: { value: "second-save-model" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存设置" }))
  await waitFor(() =>
    expect(api.settings).toHaveBeenLastCalledWith(
      { summary: expect.objectContaining({ model: "second-save-model" }) },
      6
    )
  )
})
