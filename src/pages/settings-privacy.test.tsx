// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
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
let snapshot: Snapshot
const saveSettings = vi.fn()
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot,
    pending: new Set(),
    saveSettings,
    confirm: vi.fn(),
    perform: async (_key: string, task: () => Promise<unknown>) => {
      await task()
      return true
    },
  }),
}))
vi.mock("@/lib/permissions", () => ({
  usePermissions: () => ({
    report: null,
    checking: false,
    checked: true,
    preview: true,
    pendingAction: null,
    error: null,
    request: vi.fn(),
  }),
}))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      openConfig: vi.fn().mockResolvedValue(undefined),
      openLogs: vi.fn().mockResolvedValue(undefined),
      clearHistory: vi.fn(),
    },
  }
})
beforeEach(() => {
  vi.clearAllMocks()
  Element.prototype.scrollIntoView = vi.fn()
  snapshot = structuredClone(previewSnapshot)
  snapshot.settings.retention_days = 42
  snapshot.configuration = {
    store: "files",
    config_path: "/synthetic/profile/config.toml",
    env_path: "/synthetic/profile/.env",
    log_path: "/synthetic/profile/logs",
    client_theme_pending: false,
    overrides: [],
    legacy_migration: { attempted: true, pending: 0 },
  }
})
afterEach(cleanup)
it("hides credential details and paths while preserving both directory actions", async () => {
  render(<SettingsPage initialSection="privacy" />)
  expect(screen.queryByRole("heading", { name: "凭据配置" })).toBeNull()
  expect(document.body.textContent).not.toContain("/synthetic/profile")
  fireEvent.click(screen.getByRole("button", { name: "打开配置目录" }))
  fireEvent.click(screen.getByRole("button", { name: "打开日志目录" }))
  await waitFor(() => expect(api.openConfig).toHaveBeenCalledTimes(1))
  expect(api.openLogs).toHaveBeenCalledTimes(1)
  expect(api.clearHistory).not.toHaveBeenCalled()
})
it("preserves a legacy retention value and saves unlimited as zero only after explicit submission", async () => {
  render(<SettingsPage initialSection="privacy" />)
  const select = screen.getByRole("combobox", { name: "保留天数" })
  expect(select).toHaveTextContent("42 天（当前设置）")
  expect(screen.queryByRole("spinbutton", { name: "保留天数" })).toBeNull()
  expect(saveSettings).not.toHaveBeenCalled()
  fireEvent.keyDown(select, { key: "ArrowDown" })
  for (const value of [1, 3, 7, 14, 30, 180])
    expect(
      await screen.findByRole("option", { name: `${value} 天` })
    ).toBeVisible()
  fireEvent.click(screen.getByRole("option", { name: "不限" }))
  expect(saveSettings).not.toHaveBeenCalled()
  expect(screen.getByText("不自动清理消息记录。")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "保存保留期限" }))
  expect(saveSettings).toHaveBeenCalledWith(
    { retention_days: 0 },
    "保留天数已保存"
  )
  expect(api.clearHistory).not.toHaveBeenCalled()
})

it("shows collapsible 7-day local usage diagnostics when expanded", () => {
  snapshot.usage_7d = {
    summary_requests: 5,
    summary_fallback_requests: 1,
    summary_tokens_in: 1200,
    summary_tokens_out: 340,
    tts_requests: 4,
    tts_chars: 260,
    subtitle_only_deliveries: 2,
    days: [],
    providers: [
      {
        provider: "gpt-4o-mini",
        kind: "summary",
        requests: 4,
        input_chars: 900,
        tokens_in: 1000,
        tokens_out: 280,
      },
      {
        provider: "minimax",
        kind: "tts",
        requests: 4,
        input_chars: 260,
        tokens_in: 0,
        tokens_out: 0,
      },
    ],
  }
  render(<SettingsPage initialSection="privacy" />)
  expect(screen.queryByText("AI 摘要调用")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "查看统计" }))
  expect(screen.getByText("AI 摘要调用")).toBeVisible()
  expect(screen.getByText("Token：1200 入 / 340 出")).toBeVisible()
  expect(screen.getByText("其中回退模型 1 次")).toBeVisible()
  expect(screen.getByText("约 260 字符")).toBeVisible()
  expect(screen.getByText("gpt-4o-mini (summary)")).toBeVisible()
})
