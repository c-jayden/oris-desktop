// @vitest-environment jsdom
// Keep message text hidden even if a stale snapshot still contains the playing job.
import type { ReactNode } from "react"
import { afterEach, expect, it, vi } from "vitest"
import { cleanup, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { previewSnapshot, type Snapshot, type Job } from "@/lib/api"
import { App } from "./App"

let snapshot: Snapshot = previewSnapshot
vi.mock("@/lib/permissions", () => ({
  PermissionsProvider: ({ children }: { children: ReactNode }) => children,
  usePermissions: () => ({ report: null, preview: false, pendingAction: null }),
}))
vi.mock("@/lib/workspace", () => ({
  WorkspaceProvider: ({ children }: { children: ReactNode }) => children,
  useWorkspace: () => ({
    snapshot, loading: false, ready: true, preview: false,
    pending: new Set(), actionCompletion: null, confirmation: null,
    refresh: vi.fn().mockResolvedValue(true), perform: vi.fn(), saveSettings: vi.fn(),
    closeConfirmation: vi.fn(), executeConfirmation: vi.fn(),
  }),
}))
vi.mock("@/pages/inbox", () => ({ InboxPage: () => <p>Full message body</p> }))
afterEach(cleanup)

it("unmounts content and hides the current title while preserving basic playback controls", () => {
  const job: Job = {
    id: "job-1", source_id: "source-1", source_name: "Source", kind: "speak",
    title: "Sensitive title", text: "Full message body", original_text: "Full message body",
    event_ids: [], status: "playing", wait_reason: null, error: null, priority: "normal",
    sensitivity: "normal", created_at: 0, updated_at: 0, ready_at: 0, expires_at: null, handled: false,
  }
  snapshot = {
    ...previewSnapshot,
    settings: { ...previewSnapshot.settings, onboarding_completed: true },
    jobs: [job],
    playback: { job_id: job.id, status: "playing", elapsed_ms: 0, duration_ms: 1000 },
    history_lock: { enabled: true, locked: false },
  }
  const view = render(<App />)
  expect(screen.getByText("Full message body")).toBeVisible()
  expect(screen.getByText("Sensitive title")).toBeVisible()
  snapshot = { ...snapshot, history_lock: { enabled: true, locked: true } }
  view.rerender(<App />)
  expect(screen.queryByText("Full message body")).toBeNull()
  expect(screen.queryByText("Sensitive title")).toBeNull()
  expect(screen.getByLabelText("ORIS 密码")).toBeVisible()
  expect(screen.getByRole("button", { name: "暂停播放" })).toBeEnabled()
  expect(screen.getByRole("button", { name: "静音" })).toBeEnabled()
  expect(screen.queryByRole("button", { name: "说一句话" })).toBeNull()
})
