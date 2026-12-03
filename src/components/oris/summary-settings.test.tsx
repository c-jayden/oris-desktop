// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Snapshot } from "@/lib/api"
import { SummarySettings } from "./summary-settings"

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
}

let snapshot: Snapshot
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot,
    pending: new Set(),
    saveSettings: vi.fn(),
    confirm: vi.fn(),
    perform: async (_key: string, task: () => Promise<unknown>) => {
      await task()
      return true
    },
  }),
}))

vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      settings: vi.fn().mockResolvedValue(undefined),
      secret: vi.fn().mockResolvedValue({ revision: 1 }),
      test: vi.fn().mockResolvedValue("ok"),
    },
  }
})

beforeEach(() => {
  vi.clearAllMocks()
  snapshot = structuredClone(previewSnapshot)
  snapshot.settings.summary.model = "gpt-4o"
  snapshot.secret_status.summary = true
})

afterEach(cleanup)

it("reveals fallback model fields when fallback toggle is enabled and saves style + fallback config", async () => {
  render(<SummarySettings />)
  expect(screen.queryByLabelText("回退模型")).toBeNull()

  const fallbackToggle = screen.getByRole("switch", {
    name: /启用故障回退模型/,
  })
  fireEvent.click(fallbackToggle)
  const fallbackModel = screen.getByLabelText("回退模型")
  fireEvent.change(fallbackModel, { target: { value: "qwen-turbo" } })

  fireEvent.click(screen.getByRole("button", { name: "保存设置" }))
  expect(api.settings).toHaveBeenCalledWith(
    expect.objectContaining({
      summary: expect.objectContaining({
        model: "gpt-4o",
        style: "standard",
        fallback_enabled: true,
        fallback_model: "qwen-turbo",
        fallback_reuse_key: true,
      }),
    })
  )
})
