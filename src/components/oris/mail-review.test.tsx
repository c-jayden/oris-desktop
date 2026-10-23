// @vitest-environment jsdom
import { useState } from "react"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import {
  api,
  previewSnapshot,
  type MailReviewRun,
  type Source,
} from "@/lib/api"
import { MailReview } from "./mail-review"
import { ReviewResults } from "./mail-review-results"
let runs: MailReviewRun[] = []
let snapshot = {
  ...previewSnapshot,
  settings: {
    ...previewSnapshot.settings,
    summary: { ...previewSnapshot.settings.summary, model: "fixture" },
  },
  secret_status: { ...previewSnapshot.secret_status, summary: true },
}
const source: Source = {
  id: "mail",
  name: "Fixture",
  kind: "mail",
  enabled: false,
  sensitivity: "normal",
  summary_enabled: false,
  token_hint: null,
  created_at: 1,
  config: {},
}
const run: MailReviewRun = {
  id: "review",
  source_id: "mail",
  source_name: "Fixture",
  from: "2026-10-01",
  through: "2026-10-07",
  mailbox: "INBOX",
  uid_validity: 1,
  state: "ready",
  total: 1,
  completed: 0,
  failed: 0,
  error: null,
  created_at: 1,
  model: "fixture",
}
const draft = {
  source: "mail",
  preset: "custom",
  from: run.from,
  through: run.through,
  selected: run.id,
}
vi.mock("@/lib/workspace", () => ({ useWorkspace: () => ({ snapshot }) }))
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    api: {
      ...actual.api,
      mailReviews: vi.fn(() => Promise.resolve(runs)),
      planMailReview: vi.fn(),
      startMailReview: vi.fn().mockResolvedValue(undefined),
      mailReviewItems: vi.fn().mockResolvedValue({ items: [], next: null }),
      mailReviewBody: vi.fn(),
      replayMailReviewSummary: vi.fn().mockResolvedValue("replay"),
      enqueueMailReviewSummary: vi.fn().mockResolvedValue("summary"),
    },
  }
})
beforeEach(() => {
  runs = []
  snapshot = {
    ...snapshot,
    secret_status: { ...snapshot.secret_status, summary: true },
  }
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  HTMLElement.prototype.scrollIntoView = vi.fn()
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
  vi.unstubAllGlobals()
})
it("checks a chosen range without AI and closes only after accepted analysis", async () => {
  vi.mocked(api.planMailReview).mockImplementation(
    async (source_id, from, through) => {
      runs = [{ ...run, source_id, from, through }]
      return runs[0]
    }
  )
  render(<MailReview sources={[source]} resume={{ ...draft, selected: "" }} />)
  fireEvent.click(screen.getByRole("button", { name: "历史邮件" }))
  expect(screen.getByLabelText("开始日期")).toHaveAttribute(
    "data-value",
    run.from
  )
  expect(document.querySelector('input[type="date"]')).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "检查范围" }))
  await waitFor(() =>
    expect(api.planMailReview).toHaveBeenCalledWith(
      "mail",
      run.from,
      run.through
    )
  )
  expect(api.startMailReview).not.toHaveBeenCalled()
  vi.mocked(api.startMailReview).mockRejectedValueOnce(
    new Error("fixture rejected")
  )
  fireEvent.click(await screen.findByRole("button", { name: "开始 AI 分析" }))
  expect(await screen.findByText("fixture rejected")).toBeVisible()
  expect(screen.getByRole("dialog")).toBeVisible()
  vi.mocked(api.startMailReview).mockImplementationOnce(async () => {
    runs = [{ ...run, state: "running" }]
  })
  fireEvent.click(screen.getByRole("button", { name: "开始 AI 分析" }))
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  expect(
    await screen.findByRole("status", { name: "分析状态" })
  ).toHaveTextContent("分析中 0/1")
})
it("closes before configuration and preserves the draft without ordinary auto-opening", async () => {
  snapshot = {
    ...snapshot,
    secret_status: { ...snapshot.secret_status, summary: false },
  }
  runs = [run]
  function Harness() {
    const [settings, setSettings] = useState(false)
    const [resume, setResume] = useState(draft)
    return settings ? (
      <button onClick={() => setSettings(false)}>返回页面</button>
    ) : (
      <MailReview
        sources={[source]}
        resume={resume}
        onConfigure={(value) => {
          expect(screen.queryByRole("dialog")).toBeNull()
          setResume(value)
          setSettings(true)
        }}
      />
    )
  }
  render(<Harness />)
  expect(screen.queryByRole("dialog")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "历史邮件" }))
  const trigger = await screen.findByRole("button", {
    name: "开始 AI 分析不可用，查看配置说明",
  })
  fireEvent.focus(trigger)
  fireEvent.keyDown(trigger, { key: "Tab" })
  const configure = await screen.findByRole("button", { name: "前往配置" })
  expect(configure).toHaveFocus()
  fireEvent.click(configure)
  fireEvent.click(await screen.findByText("返回页面"))
  expect(screen.queryByRole("dialog")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "历史邮件" }))
  expect(screen.getByLabelText("开始日期")).toHaveAttribute(
    "data-value",
    draft.from
  )
  expect(api.planMailReview).not.toHaveBeenCalled()
  expect(api.startMailReview).not.toHaveBeenCalled()
})
it("shows zero-new reuse without another analysis or summary request", async () => {
  vi.mocked(api.planMailReview).mockImplementation(async () => {
    const result = {
      ...run,
      state: "completed",
      completed: 1,
      reused: true,
      summary_job: "summary",
      summary_status: "completed",
    }
    runs = [result]
    return result
  })
  render(
    <MailReview
      sources={[source]}
      openOnMount
      resume={{ ...draft, selected: "" }}
    />
  )
  fireEvent.click(screen.getByRole("button", { name: "检查范围" }))
  expect(await screen.findByText("没有新增邮件，已复用上次结果")).toBeVisible()
  expect(screen.queryByRole("button", { name: "开始 AI 分析" })).toBeNull()
  expect(api.startMailReview).not.toHaveBeenCalled()
  expect(api.enqueueMailReviewSummary).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "查看已有结果" }))
  expect(await screen.findByLabelText("回顾记录")).toBeVisible()
  expect(screen.queryByLabelText("开始日期")).toBeNull()
})
it("does not call failed or pending work fully reused", async () => {
  vi.mocked(api.planMailReview).mockImplementation(async () => {
    const result = {
      ...run,
      state: "partial",
      total: 2,
      completed: 1,
      failed: 1,
      reused: false,
    }
    runs = [result]
    return result
  })
  render(
    <MailReview
      sources={[source]}
      openOnMount
      resume={{ ...draft, selected: "" }}
    />
  )
  fireEvent.click(screen.getByRole("button", { name: "检查范围" }))
  expect(
    await screen.findByRole("button", { name: "重试未完成项" })
  ).toBeVisible()
  expect(screen.queryByText("没有新增邮件，已复用上次结果")).toBeNull()
})
it("keeps external task status independent from historical detail selection", async () => {
  const old = {
    ...run,
    id: "old",
    source_name: "Older",
    state: "completed",
    completed: 1,
    summary_job: "old-summary",
    summary_status: "completed",
  }
  const current = {
    ...run,
    id: "current",
    source_name: "Current",
    state: "running",
    created_at: 5,
  }
  runs = [old, current]
  const onDraftChange = vi.fn()
  render(
    <MailReview
      sources={[source]}
      resume={draft}
      onDraftChange={onDraftChange}
    />
  )
  expect(
    await screen.findByRole("status", { name: "分析状态" })
  ).toHaveTextContent("分析中")
  fireEvent.click(screen.getByRole("button", { name: "查看详情" }))
  fireEvent.keyDown(await screen.findByRole("combobox", { name: "回顾记录" }), {
    key: "ArrowDown",
  })
  fireEvent.click(await screen.findByRole("option", { name: /Older/ }))
  expect(document.querySelector('[aria-label="分析状态"]')).toHaveTextContent(
    "分析中 0/1"
  )
  expect(screen.queryByLabelText("开始日期")).toBeNull()
  expect(screen.queryByRole("button", { name: "检查范围" })).toBeNull()
  expect(onDraftChange).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "再次播报" }))
  await waitFor(() =>
    expect(api.replayMailReviewSummary).toHaveBeenCalledWith(
      "old",
      expect.any(String)
    )
  )
  expect(api.startMailReview).not.toHaveBeenCalled()
})
it("reads original text independently in the dedicated detail dialog", async () => {
  runs = [{ ...run, state: "completed", completed: 1 }]
  const item = {
    key: "key",
    summary_owner: null,
    uid: 82,
    state: "done",
    header: {
      uid: 82,
      subject: "真实标题",
      from: "fixture",
      date: "2026-10-01",
      body: "",
    },
    body_state: "not_loaded",
    message: null,
    analysis: null,
    error: null,
    reminded_at: null,
    notification_job: null,
  }
  vi.mocked(api.mailReviewItems).mockResolvedValue({
    items: [item],
    next: null,
  })
  vi.mocked(api.mailReviewBody).mockResolvedValue({
    ...item,
    body_state: "loaded",
    message: {
      ...item.header,
      body: "\n\n<script>plain text</script>\n \n\n    code()\n\n",
    },
  })
  render(<MailReview sources={[source]} />)
  fireEvent.click(await screen.findByRole("button", { name: "查看详情" }))
  expect(await screen.findByText("真实标题")).toBeVisible()
  expect(api.mailReviewBody).not.toHaveBeenCalled()
  fireEvent.click(screen.getByText("查看原文"))
  expect(await screen.findByText(/<script>plain text/)).toHaveTextContent(
    "<script>plain text</script>"
  )
  expect(document.querySelector("pre")?.textContent).toBe(
    "<script>plain text</script>\n\n    code()"
  )
  expect(api.startMailReview).not.toHaveBeenCalled()
  fireEvent.keyDown(document.activeElement!, { key: "Escape" })
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
})

it("keeps checked-only drafts out of history and preserves the planned form on reopen", async () => {
  runs = []
  vi.mocked(api.planMailReview).mockImplementation(async () => ({
    ...run,
    total: 5,
    completed: 4,
    analysis_started: false,
  }))
  render(<MailReview sources={[source]} resume={{ ...draft, selected: "" }} />)
  fireEvent.click(screen.getByRole("button", { name: "历史邮件" }))
  fireEvent.click(screen.getByRole("button", { name: "检查范围" }))
  expect(await screen.findByText(/5 封邮件.*4 封已有结果/)).toBeVisible()
  expect(screen.queryByRole("button", { name: "查看结果" })).toBeNull()
  expect(screen.queryByRole("status", { name: "分析状态" })).toBeNull()
  fireEvent.click(screen.getAllByRole("button", { name: "关闭" })[0])
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
  fireEvent.click(screen.getByRole("button", { name: "历史邮件" }))
  expect(await screen.findByText(/5 封邮件.*4 封已有结果/)).toBeVisible()
  expect(api.planMailReview).toHaveBeenCalledTimes(1)
  expect(api.startMailReview).not.toHaveBeenCalled()
})
it("keeps evidence collapsed and removes repetitive deadline and playback boilerplate", async () => {
  runs = [{ ...run, state: "completed", completed: 1, analysis_started: true }]
  const item = {
    key: "hierarchy",
    summary_owner: null,
    uid: 1,
    state: "done",
    header: {
      uid: 1,
      subject: "需要确认的账户状态",
      from: "A very long sender <sender@example.test>",
      date: "Thu, 15 Oct 2026 04:29:39 +0000",
      body: "",
    },
    body_state: "not_loaded",
    message: null,
    analysis: {
      category: "important" as const,
      basis: "body",
      summary: "账户申请已通过。",
      reason: "原邮件说明审核通过。",
      evidence: "审核通过",
      deadline: null,
    },
    error: null,
    reminded_at: null,
    notification_job: null,
  }
  vi.mocked(api.mailReviewItems).mockResolvedValue({
    items: [item],
    next: null,
  })
  render(<MailReview sources={[source]} />)
  fireEvent.click(await screen.findByRole("button", { name: "查看详情" }))
  expect(
    await screen.findByRole("heading", { name: "需要确认的账户状态" })
  ).toBeVisible()
  expect(screen.getByText("账户申请已通过。")).toBeVisible()
  expect(screen.queryByText("原邮件说明审核通过。")).toBeNull()
  expect(document.querySelector('[data-slot="sheet-content"]')).toHaveAttribute(
    "data-side",
    "right"
  )
  expect(screen.queryByText("原文未提供明确截止时间")).toBeNull()
  expect(screen.queryByText("历史回顾按整批汇总，不逐封播报。")).toBeNull()
  expect(
    document.querySelector(".mail-result-meta time")?.textContent
  ).not.toContain("Thu,")
  expect(screen.getByRole("button", { name: "查看原文" })).toHaveAttribute(
    "data-variant",
    "text"
  )
})

it("opens evidence in the existing sheet without fetching original text or running AI", async () => {
  runs = [{ ...run, state: "completed", completed: 1, analysis_started: true }]
  const item = {
    key: "drawer",
    summary_owner: null,
    uid: 1,
    state: "done",
    header: {
      uid: 1,
      subject: "抽屉测试",
      from: "fixture",
      date: "2026-10-01T00:00:00Z",
      body: "",
    },
    body_state: "not_loaded",
    message: null,
    analysis: {
      category: "important" as const,
      basis: "body",
      summary: "状态更新",
      reason: "原文依据",
      evidence: "已通过",
      deadline: null,
    },
    error: null,
    reminded_at: null,
    notification_job: null,
  }
  vi.mocked(api.mailReviewItems).mockResolvedValue({
    items: [item],
    next: null,
  })
  render(<MailReview sources={[source]} />)
  fireEvent.click(await screen.findByRole("button", { name: "查看详情" }))
  fireEvent.click(await screen.findByRole("button", { name: "判断依据" }))
  expect(await screen.findByText("原文依据")).toBeVisible()
  expect(screen.getAllByRole("dialog")).toHaveLength(1)
  expect(api.mailReviewBody).not.toHaveBeenCalled()
  expect(api.startMailReview).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "返回结果列表" }))
  expect(await screen.findByRole("button", { name: "查看原文" })).toBeVisible()
})

it("preserves later result pages and the open original across progress refreshes", async () => {
  const makeItem = (uid: number) => {
    const message = {
      uid,
      subject: `Mail ${uid}`,
      from: "fixture@example.test",
      date: "2026-10-24",
      body: `Original body ${uid}`,
    }
    return {
      key: `mail-${uid}`,
      uid,
      state: "done",
      header: message,
      message,
      body_state: "loaded",
      analysis: null,
      error: null,
      reminded_at: null,
      notification_job: null,
      summary_owner: null,
    }
  }
  vi.mocked(api.mailReviewItems).mockImplementation(async (_id, cursor) => ({
    items: [makeItem(cursor === null ? 1 : 2)],
    next: cursor === null ? 1 : null,
  }))
  const view = render(<ReviewResults run={run} />)
  fireEvent.click(await screen.findByRole("button", { name: "加载更多" }))
  await screen.findByRole("heading", { name: "Mail 2" })
  fireEvent.click(screen.getAllByRole("button", { name: "查看原文" })[1])
  await screen.findByText("Original body 2")
  view.rerender(<ReviewResults run={{ ...run, completed: 1 }} />)
  await waitFor(() => expect(api.mailReviewItems).toHaveBeenCalledTimes(4))
  expect(screen.getByText("Original body 2")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "返回结果列表" }))
  expect(screen.getByRole("heading", { name: "Mail 2" })).toBeVisible()
})

it("keeps a loaded empty review visible while progress refresh is pending", async () => {
  vi.mocked(api.mailReviewItems).mockResolvedValue({ items: [], next: null })
  const view = render(<ReviewResults run={{ ...run, total: 0 }} />)
  await screen.findByText("这个范围内没有邮件。")
  let finish!: (value: { items: []; next: null }) => void
  vi.mocked(api.mailReviewItems).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  view.rerender(<ReviewResults run={{ ...run, total: 0, completed: 1 }} />)
  await waitFor(() => expect(finish).toBeDefined())
  expect(screen.getByText("这个范围内没有邮件。")).toBeVisible()
  await act(async () => finish({ items: [], next: null }))
})
