import { expect, it } from "vitest"
import type { MailReviewRun } from "./api"
import { visibleReviewTask, reviewTaskLabel } from "./review-task"
it("prefers executing work then the latest task independently of list order", () => {
  const base = {
    id: "a",
    state: "completed",
    created_at: 1,
    updated_at: 2,
    total: 3,
    completed: 3,
    failed: 0,
  } as MailReviewRun
  const active = {
      ...base,
      id: "running",
      state: "running",
      created_at: 0,
      completed: 1,
    },
    latest = { ...base, id: "latest", updated_at: 5 },
    draft = { ...base, id: "new-draft", state: "ready", updated_at: 99 }
  expect(visibleReviewTask([latest, draft, active, base])?.id).toBe("running")
  expect(visibleReviewTask([base, draft, latest])?.id).toBe("latest")
  expect(reviewTaskLabel({ ...base, summary_status: "completed" })).toBe(
    "已播报"
  )
  expect(reviewTaskLabel({ ...base, summary_status: "queued" })).toBe(
    "已加入待播"
  )
})
it("respects explicit draft markers and retains legacy completed and reused results", () => {
  const legacy = {
    id: "legacy",
    state: "completed",
    total: 2,
    completed: 2,
    failed: 0,
    created_at: 1,
    updated_at: 1,
    model: "",
  } as MailReviewRun
  const draft = {
    ...legacy,
    id: "draft",
    state: "ready",
    analysis_started: false,
    summary_job: "not-a-start",
    updated_at: 10,
  }
  expect(visibleReviewTask([draft, legacy])?.id).toBe("legacy")
  const reused = {
    ...legacy,
    id: "reused",
    state: "ready",
    analysis_started: true,
    updated_at: 20,
  }
  expect(visibleReviewTask([draft, reused, legacy])?.id).toBe("reused")
})
