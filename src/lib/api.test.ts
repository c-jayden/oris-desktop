// Regression checks for this UI module. Mock data keeps these tests separate from real services.
import { beforeEach, describe, expect, it, vi } from "vitest"
import { api, previewSnapshot } from "./api"

const tauri = vi.hoisted(() => ({
  invoke: vi.fn(),
  isTauri: vi.fn(() => false),
}))
vi.mock("@tauri-apps/api/core", () => tauri)
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }))

beforeEach(() => {
  tauri.invoke.mockReset()
  tauri.isTauri.mockReturnValue(false)
})

describe("desktop boundary", () => {
  it("shows an explicit empty preview without pretending to connect", async () => {
    expect(await api.snapshot()).toBe(previewSnapshot)
    expect(previewSnapshot.jobs).toEqual([])
    expect(previewSnapshot.diagnostics.api_running).toBe(false)
    await expect(api.speak("Hello")).rejects.toThrow("界面预览")
    expect(tauri.invoke).not.toHaveBeenCalled()
  })
  it("sends private confirmation and source arguments in snake_case", async () => {
    tauri.isTauri.mockReturnValue(true)
    tauri.invoke.mockResolvedValue(undefined)
    await api.job("job-1", "play", true)
    expect(tauri.invoke).toHaveBeenCalledWith("job_action", {
      id: "job-1",
      action: "play",
      confirm_private: true,
    })
    await api.test("mail", "source-1")
    expect(tauri.invoke).toHaveBeenCalledWith("test_connection", {
      kind: "mail",
      source_id: "source-1",
    })
  })
})
