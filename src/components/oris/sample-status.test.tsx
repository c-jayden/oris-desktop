// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { previewSnapshot, type Job } from "@/lib/api"
import { SampleStatus } from "./sample-status"
const { confirm, perform } = vi.hoisted(() => ({
  confirm: vi.fn(),
  perform: vi.fn(),
}))
const job: Job = {
  id: "sample",
  source_id: "local-ui",
  source_name: "试听",
  kind: "speak",
  title: "试听",
  text: "你好",
  original_text: "你好",
  event_ids: [],
  status: "queued",
  wait_reason: "quiet",
  error: null,
  priority: "normal",
  sensitivity: "private",
  created_at: 0,
  updated_at: 0,
  ready_at: 0,
  expires_at: null,
  handled: false,
}
vi.mock("@/lib/workspace", () => ({
  useWorkspace: () => ({
    snapshot: {
      ...previewSnapshot,
      jobs: [job],
      onboarding: { sample_job_id: "sample", sample_completed: false },
    },
    pending: new Set(),
    confirm,
    perform,
  }),
}))
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})
it("shows the reason an audition has not spoken", () => {
  render(<SampleStatus />)
  expect(screen.getByRole("status")).toHaveTextContent("勿扰中")
  expect(screen.getByRole("button", { name: "现在播放" })).toBeEnabled()
})
it("requires private-message approval before manual audition playback", () => {
  render(<SampleStatus />)
  fireEvent.click(screen.getByRole("button", { name: "现在播放" }))
  expect(confirm).toHaveBeenCalledWith(
    expect.objectContaining({
      title: "现在播放这段试听？",
      label: "确认并播放",
    })
  )
  expect(perform).not.toHaveBeenCalled()
})
