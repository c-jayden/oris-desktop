import { expect, it } from "vitest"
import { summaryFeedback } from "./summary-state"
import type { Job } from "./api"
const job = {
  status: "pending_summary",
  ready_at: 1792553000000,
  error: "Provider request timed out; it was not automatically retried",
  wait_reason: "summary_retry_scheduled",
  summary_retry: { attempts: 1, attempt_id: null, failure_kind: "timeout" },
} as Job
it("distinguishes scheduled retry, active retry and exhausted recovery", () => {
  const waiting = summaryFeedback(job)!
  expect(waiting.label).toBe("等待重试")
  expect(waiting.canRetry).toBe(false)
  expect(waiting.error).not.toContain("未自动重试")
  const active = summaryFeedback({
    ...job,
    summary_retry: {
      ...job.summary_retry!,
      attempt_id: "attempt-2",
      attempts: 2,
    },
  })!
  expect(active.label).toBe("正在整理")
  expect(active.running).toBe(true)
  expect(active.error).toBeNull()
  expect(active.canRetry).toBe(false)
  const failed = summaryFeedback({
    ...job,
    status: "failed",
    wait_reason: "summary_retry_exhausted",
    summary_retry: { ...job.summary_retry!, attempts: 3 },
  })!
  expect(failed.description).toContain("已尝试 3 次")
  expect(failed.stopped).toBe(true)
  expect(failed.canRetry).toBe(true)
  expect(summaryFeedback({ ...job, status: "queued", error: null })).toBeNull()
})
it("offers recovery for legacy pending errors and stops configuration failures", () => {
  expect(summaryFeedback({ ...job, summary_retry: undefined })?.canRetry).toBe(
    true
  )
  const config = summaryFeedback({
    ...job,
    status: "failed",
    wait_reason: "summary_needs_attention",
    summary_retry: { attempts: 1, failure_kind: "authentication" },
  })!
  expect(config.description).toContain("检查 AI 摘要设置")
  expect(config.stopped).toBe(true)
})

it("reports compression as content processing and does not blame AI settings for long content", () => {
  const active = {
    ...job,
    error: null,
    summary_retry: { attempts: 1, attempt_id: "active" },
    content: { stage: "compressing", completed_steps: 2 },
  } as Job
  expect(summaryFeedback(active)?.label).toBe("正在精简播报")
  const failed = {
    ...job,
    status: "failed",
    wait_reason: "summary_needs_attention",
    summary_retry: { attempts: 1, failure_kind: "invalid_response" },
  } as Job
  expect(summaryFeedback(failed)?.description).not.toContain(
    "请检查 AI 摘要设置"
  )
  expect(summaryFeedback(failed)?.description).toContain("成功步骤")
})

it("explains classification recovery before summary generation", () => {
  const result = summaryFeedback({
    ...job,
    content: { stage: "classifying" } as Job["content"],
    summary_retry: { ...job.summary_retry, attempt_id: "active", attempts: 1 },
  } as Job)!
  expect(result.label).toBe("正在检查邮件类型")
  expect(result.canRetry).toBe(false)
  expect(result.description).toContain("原文仍保留")
})
