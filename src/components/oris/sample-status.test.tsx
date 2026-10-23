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
it("plays an audition without sensitivity approval", () => {
  render(<SampleStatus />)
  fireEvent.click(screen.getByRole("button", { name: "现在播放" }))
  expect(confirm).not.toHaveBeenCalled()
  expect(perform).toHaveBeenCalled()
})
it.each([
  ["skipped", "试听已跳过。"],
  ["cancelled", "试听已取消。"],
  ["expired", "试听已过期。"],
  ["playing", "正在播放试听。"],
  ["synthesizing", "正在准备试听。"],
  ["completed", "试听已结束。"],
])("describes %s without falsely saying it is queued", (status, label) => {
  const previous = { status: job.status, wait_reason: job.wait_reason }
  job.status = status
  job.wait_reason = null
  try {
    render(<SampleStatus />)
    expect(screen.getByRole("status")).toHaveTextContent(label)
  } finally {
    job.status = previous.status
    job.wait_reason = previous.wait_reason
  }
})
