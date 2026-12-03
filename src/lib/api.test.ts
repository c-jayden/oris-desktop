// Check command names, payloads and browser-preview boundaries through a mocked Tauri transport.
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
  it("pins MiniMax credential writes and removals to the target reviewed by the user", async () => {
    tauri.isTauri.mockReturnValue(true)
    const target = "https://example.test/v1/t2a_v2"
    await api.secret("minimax_custom", "fixture-only-key", 2, target)
    await api.removeSecret("minimax_custom", 3, target)
    await api.removeSecret("calendar_ics", 1)
    expect(tauri.invoke.mock.calls).toEqual([
      [
        "save_secret_revision",
        {
          name: "minimax_custom",
          value: "fixture-only-key",
          revision: 2,
          expected_origin: target,
        },
      ],
      [
        "remove_secret_revision",
        { name: "minimax_custom", revision: 3, expected_origin: target },
      ],
      ["remove_secret_revision", { name: "calendar_ics", revision: 1 }],
    ])
  })
  it("keeps history access separate from speech controls", async () => {
    tauri.isTauri.mockReturnValue(true)
    tauri.invoke.mockResolvedValue(undefined)
    await api.configureHistoryPassword("test-password")
    await api.unlockHistory("test-password")
    await api.lockHistory()
    await api.unlockHistoryFace()
    await api.setMuted(true)
    await api.checkAndSpeak()
    expect(tauri.invoke.mock.calls).toEqual([
      ["configure_history_password", { password: "test-password" }],
      ["unlock_history", { password: "test-password" }],
      ["lock_history", undefined],
      ["unlock_history_face", undefined],
      ["set_muted", { muted: true }],
      ["check_and_speak", undefined],
    ])
  })
  it("shows an explicit empty preview without pretending to connect", async () => {
    expect(await api.snapshot()).toBe(previewSnapshot)
    expect(previewSnapshot.jobs).toEqual([])
    expect(previewSnapshot.diagnostics.api_running).toBe(false)
    await expect(api.speak("Hello")).rejects.toThrow("界面预览")
    expect(tauri.invoke).not.toHaveBeenCalled()
  })
  it("sends playback and source arguments without sensitivity confirmation", async () => {
    tauri.isTauri.mockReturnValue(true)
    tauri.invoke.mockResolvedValue(undefined)
    await api.job("job-1", "play")
    expect(tauri.invoke).toHaveBeenCalledWith("job_action", {
      id: "job-1",
      action: "play",
    })
    await api.test("mail", "source-1")
    expect(tauri.invoke).toHaveBeenCalledWith("test_connection", {
      kind: "mail",
      source_id: "source-1",
    })
  })
})

it("queries available voices without passing credentials or draft URLs from the UI", async () => {
  tauri.isTauri.mockReturnValue(true)
  tauri.invoke.mockResolvedValue([])
  expect(await api.voices()).toEqual([])
  expect(tauri.invoke).toHaveBeenCalledWith("get_available_voices", undefined)
  await api.voices(true)
  expect(tauri.invoke).toHaveBeenLastCalledWith("get_available_voices", {
    refresh: true,
  })
})

it("saves SMS topics as a partial update without sending stale source configuration", async () => {
  tauri.isTauri.mockReturnValue(true)
  tauri.invoke.mockResolvedValue({})
  await api.saveSmsTopics("sms", ["活动推广"])
  expect(tauri.invoke).toHaveBeenCalledWith("save_sms_topics", {
    source_id: "sms",
    topics: ["活动推广"],
  })
})

it("opens the fixed MiniMax console without accepting a URL or credential argument", async () => {
  tauri.isTauri.mockReturnValue(true)
  tauri.invoke.mockResolvedValue(undefined)
  await api.openMinimaxConsole()
  expect(tauri.invoke).toHaveBeenCalledWith("open_minimax_console", undefined)
})
