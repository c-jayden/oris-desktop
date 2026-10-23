// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { afterEach, expect, it, vi } from "vitest"
import type { Job } from "@/lib/api"
import { ReadingPoints } from "./reading-points"
afterEach(cleanup)
const raw =
  "The source says that payment of 500 USD is prohibited unless prior approval is recorded."
const base = {
  id: "j",
  content: {
    facts: [
      {
        event_id: "e",
        start: 0,
        end: raw.length,
        quote: raw,
        text: raw,
        kind: "critical_source",
      },
      {
        event_id: "e",
        start: 90,
        end: 120,
        quote: "p=abc123abc123abc123abc123",
        text: "p=abc123abc123abc123abc123",
        kind: "critical_source",
      },
    ],
  },
} as Job
it("never projects raw safety facts as user points and requests a versioned derivation on demand", () => {
  const prepare = vi.fn()
  const proof = vi.fn()
  const { rerender } = render(
    <ReadingPoints
      job={base}
      events={[]}
      language="zh"
      busy={false}
      onPrepare={prepare}
      onEvidence={proof}
    />
  )
  expect(screen.queryByText(raw)).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "查看要点" }))
  expect(prepare).toHaveBeenCalledWith(false)
  expect(screen.queryByText(raw)).toBeNull()
  expect(screen.queryByText(/p=abc/)).toBeNull()
  const job = {
    ...base,
    content: {
      ...base.content!,
      reading: {
        version: "reading-v1",
        key: "v",
        language: "zh",
        state: "ready",
        points: [
          {
            topic: "付款条件",
            summary: "原邮件要求审批通过前不得付款500美元。",
            evidence: [0],
          },
        ],
      },
    },
  }
  rerender(
    <ReadingPoints
      job={job}
      events={[]}
      language="zh"
      busy={false}
      onPrepare={prepare}
      onEvidence={proof}
    />
  )
  expect(
    screen.getByText("原邮件要求审批通过前不得付款500美元。")
  ).toBeVisible()
  expect(screen.getByText(raw)).not.toBeVisible()
  fireEvent.click(screen.getByText("查看依据"))
  expect(screen.getByText(raw)).toBeVisible()
  expect(screen.queryByText(/原文位置/)).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "查看本次整理依据" }))
  expect(proof).toHaveBeenCalledWith("e")
  expect(base.content!.facts).toHaveLength(2)
})
it("offers bounded retry rather than falling back to untranslated evidence", () => {
  const prepare = vi.fn()
  const job = {
    ...base,
    content: {
      ...base.content!,
      reading: {
        version: "reading-v1",
        key: "v",
        language: "zh",
        state: "failed",
        error: "服务请求超时",
        points: [],
      },
    },
  }
  render(
    <ReadingPoints
      job={job}
      events={[]}
      language="zh"
      busy={false}
      onPrepare={prepare}
      onEvidence={() => {}}
    />
  )
  fireEvent.click(screen.getByRole("button", { name: "查看要点" }))
  fireEvent.click(screen.getByRole("button", { name: "重试要点" }))
  expect(prepare).toHaveBeenLastCalledWith(true)
  expect(screen.queryByText(raw)).toBeNull()
})
