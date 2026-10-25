// Regression checks for this UI module. Mock data keeps these tests separate from real services.
// @vitest-environment jsdom
import { beforeEach, afterEach, describe, expect, it, vi } from "vitest"
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Job, type Snapshot } from "@/lib/api"
import { WorkspaceProvider, useWorkspace } from "@/lib/workspace"
import { ConfirmDialog } from "@/components/oris/confirm-dialog"
import { InboxPage } from "./inbox"

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: () => true,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      job: vi.fn().mockResolvedValue(undefined),
      mailOriginal: vi.fn(),
      messages: vi.fn(),
      messageDetail: vi.fn(),
      messageEvents: vi.fn(),
      messageText: vi.fn(),
      onChanged: vi.fn().mockResolvedValue(() => {}),
    },
  }
})

const baseJob: Job = {
  id: "job-1",
  source_id: "mail-1",
  source_name: "工作邮箱",
  kind: "event",
  title: "请确认交付时间",
  text: "对方希望明天下午交付。",
  original_text: "请确认明天下午交付。",
  event_ids: [],
  status: "queued",
  wait_reason: "identity_required",
  error: null,
  priority: "normal",
  sensitivity: "private",
  created_at: 1780000000000,
  updated_at: 1780000000000,
  ready_at: 1780000000000,
  expires_at: null,
  handled: false,
}
let currentSnapshot: Snapshot

function DialogHost() {
  const workspace = useWorkspace()
  return (
    <>
      <InboxPage navigate={() => {}} />
      <ConfirmDialog
        confirmation={workspace.confirmation}
        busy={workspace.pending.has("confirm")}
        onClose={workspace.closeConfirmation}
        onConfirm={workspace.executeConfirmation}
      />
    </>
  )
}

beforeEach(() => {
  vi.clearAllMocks()
  vi.stubGlobal(
    "matchMedia",
    vi.fn().mockReturnValue({
      matches: false,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })
  )
  currentSnapshot = {
    ...previewSnapshot,
    settings: { ...previewSnapshot.settings, onboarding_completed: true },
    jobs: [baseJob],
  }
  vi.mocked(api.snapshot).mockImplementation(async () => currentSnapshot)
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

describe("message actions", () => {
  it("requires an explicit original-text action when an event summary failed", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [{ ...baseJob, status: "failed", text: "", error: "摘要生成失败" }],
    }
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    fireEvent.click(await screen.findByRole("button", { name: "播放原文" }))
    await waitFor(() =>
      expect(api.job).toHaveBeenCalledWith("job-1", "play_original")
    )
  })
  it("does not offer original-text playback for aggregated briefings", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [{ ...baseJob, kind: "briefing" }],
    }
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    await screen.findByRole("button", { name: "现在播放" })
    expect(screen.queryByRole("button", { name: "播放原文" })).toBeNull()
  })
  it("plays any message without sensitivity confirmation", async () => {
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    fireEvent.click(await screen.findByRole("button", { name: "现在播放" }))
    await waitFor(() => expect(api.job).toHaveBeenCalledWith("job-1", "play"))
  })
  it("keeps played-but-unhandled messages outside the default pending view", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [{ ...baseJob, status: "completed", sensitivity: "normal" }],
    }
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    expect(await screen.findByText("现在没有待播消息")).toBeInTheDocument()
    fireEvent.click(screen.getByRole("radio", { name: "未处理" }))
    expect(screen.getByRole("button", { name: "重新播放" })).toBeInTheDocument()
    expect(
      screen.getByRole("button", { name: "标记已处理" })
    ).toBeInTheDocument()
  })
  it("does not show replay loading while marking a message handled", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [{ ...baseJob, status: "completed", sensitivity: "normal" }],
    }
    let finish!: () => void
    vi.mocked(api.job).mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve
        })
    )
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    fireEvent.click(await screen.findByRole("radio", { name: "未处理" }))
    const replay = await screen.findByRole("button", { name: "重新播放" })
    const handled = screen.getByRole("button", { name: "标记已处理" })
    fireEvent.click(handled)
    await waitFor(() => expect(handled).toHaveAttribute("aria-busy", "true"))
    expect(replay).toHaveAttribute("aria-busy", "false")
    expect(replay).toBeDisabled()
    expect(replay.querySelectorAll("svg")).toHaveLength(1)
    expect(replay.querySelector(".animate-spin")).toBeNull()
    expect(handled.querySelectorAll("svg")).toHaveLength(1)
    await act(async () => finish())
    await waitFor(() => expect(replay).toBeEnabled())
  })
  it("replaces only the replay icon during replay and normalizes old titles", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [
        {
          ...baseJob,
          title: "重播 · 重播 · 晚上好",
          status: "completed",
          sensitivity: "normal",
        },
      ],
    }
    let finish!: () => void
    vi.mocked(api.job).mockImplementationOnce(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve
        })
    )
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    fireEvent.click(await screen.findByRole("radio", { name: "未处理" }))
    const replay = await screen.findByRole("button", { name: "重新播放" })
    expect(
      screen.getByRole("heading", { name: "重播 · 晚上好" })
    ).toBeInTheDocument()
    expect(screen.queryByText("重播 · 重播 · 晚上好")).not.toBeInTheDocument()
    fireEvent.click(replay)
    await waitFor(() => expect(replay).toHaveAttribute("aria-busy", "true"))
    expect(replay.querySelectorAll("svg")).toHaveLength(1)
    expect(screen.getByRole("button", { name: "标记已处理" })).toHaveAttribute(
      "aria-busy",
      "false"
    )
    await act(async () => finish())
    await waitFor(() => expect(replay).toHaveAttribute("aria-busy", "false"))
  })
  it("hides handled messages until the all filter is selected", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [{ ...baseJob, status: "completed", handled: true }],
    }
    render(
      <WorkspaceProvider>
        <DialogHost />
      </WorkspaceProvider>
    )
    expect(await screen.findByText("现在没有待播消息")).toBeInTheDocument()
    fireEvent.click(screen.getByRole("radio", { name: "全部" }))
    expect(
      await screen.findByRole("button", { name: "标记未处理" })
    ).toBeInTheDocument()
  })
})

it("keeps history rows concise while preserving full detail text", async () => {
  currentSnapshot = {
    ...currentSnapshot,
    jobs: [{ ...baseJob, status: "completed", sensitivity: "normal" }],
  }
  const { container } = render(
    <WorkspaceProvider>
      <InboxPage history navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByRole("button", { name: "重新播放" })
  expect(container.querySelector(".message-row-history")).not.toBeNull()
  expect(container.querySelector(".message-row-preview")).toBeNull()
  expect(container.querySelector(".detail-content")).toHaveTextContent(
    baseJob.text
  )
})

it("searches original members and exposes archive and confirmed single-record deletion", async () => {
  currentSnapshot.jobs = [
    {
      ...baseJob,
      id: "summary",
      kind: "briefing",
      status: "completed",
      title: "合并汇总",
      event_ids: ["original"],
    },
  ]
  currentSnapshot.events = [
    {
      id: "original",
      source_id: "mail-1",
      source: "工作邮箱",
      title: "原始标题",
      body: "独特成员关键词",
      conversation_id: "fixture",
      priority: "normal",
      sensitivity: "normal",
      created_at: 1780000000000,
      handled: false,
    },
  ]
  render(
    <WorkspaceProvider>
      <InboxPage history navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText("合并汇总", { selector: ".message-row-title" })
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: "独特成员关键词" },
  })
  expect(screen.getByText(/原始消息命中/)).toBeVisible()
  expect(
    screen.getAllByText("合并汇总", { selector: ".message-row-title" })
  ).toHaveLength(1)
  expect(screen.queryByText("当前详情")).toBeNull()
  expect(
    document
      .querySelector(".reading-copy")!
      .compareDocumentPosition(
        document.querySelector(".detail-record-actions")!
      ) & Node.DOCUMENT_POSITION_FOLLOWING
  ).toBeTruthy()
  fireEvent.click(screen.getByRole("button", { name: "删除" }))
  expect(api.job).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "保留记录" }))
  expect(api.job).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "删除" }))
  fireEvent.click(screen.getByRole("button", { name: "删除这条记录" }))
  await waitFor(() => expect(api.job).toHaveBeenCalledWith("summary", "delete"))
})

it("separates archived records and restores them through an explicit action", async () => {
  currentSnapshot.jobs = [{ ...baseJob, archived: true, status: "completed" }]
  render(
    <WorkspaceProvider>
      <InboxPage history navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText("还没有播报记录")
  fireEvent.click(screen.getByRole("radio", { name: "已归档" }))
  fireEvent.click(await screen.findByRole("button", { name: "恢复" }))
  await waitFor(() => expect(api.job).toHaveBeenCalledWith("job-1", "restore"))
})

it("selects only visible rows and clears selection when the search changes", async () => {
  currentSnapshot.jobs = [
    { ...baseJob, status: "completed" },
    { ...baseJob, id: "hidden", status: "completed", title: "另一条记录" },
  ]
  render(
    <WorkspaceProvider>
      <InboxPage history navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText(baseJob.title, { selector: ".message-row-title" })
  fireEvent.click(screen.getByRole("button", { name: "批量选择" }))
  fireEvent.change(screen.getByRole("searchbox"), {
    target: { value: baseJob.title },
  })
  fireEvent.click(
    screen.getByRole("checkbox", { name: "全选当前展示的 1 条记录" })
  )
  expect(screen.getByText("已选 1 条")).toBeVisible()
  fireEvent.click(screen.getByRole("button", { name: "批量删除" }))
  expect(
    screen.getByRole("heading", { name: "删除选中的 1 条记录？" })
  ).toBeVisible()
  expect(api.job).not.toHaveBeenCalled()
  fireEvent.click(screen.getByRole("button", { name: "保留记录" }))
  fireEvent.change(screen.getByRole("searchbox"), { target: { value: "" } })
  expect(screen.getByText("已选 0 条")).toBeVisible()
  expect(screen.getByRole("button", { name: "批量删除" })).toBeDisabled()
})

it("retains only failed selections and never reports a partial batch as fully successful", async () => {
  currentSnapshot.jobs = [
    { ...baseJob, status: "completed" },
    { ...baseJob, id: "failed", status: "completed", title: "失败记录" },
  ]
  vi.mocked(api.job).mockImplementation(async (id) => {
    if (id === "failed") throw new Error("记录已改变")
  })
  render(
    <WorkspaceProvider>
      <InboxPage history navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText(baseJob.title, { selector: ".message-row-title" })
  fireEvent.click(screen.getByRole("button", { name: "批量选择" }))
  fireEvent.click(
    screen.getByRole("checkbox", { name: "全选当前展示的 2 条记录" })
  )
  fireEvent.click(screen.getByRole("button", { name: "批量归档" }))
  await waitFor(() =>
    expect(
      screen.getByRole("checkbox", { name: "选择记录：失败记录" })
    ).toBeChecked()
  )
  await waitFor(() =>
    expect(
      screen.getByRole("checkbox", { name: `选择记录：${baseJob.title}` })
    ).not.toBeChecked()
  )
  expect(screen.getAllByText(/1 条成功，1 条失败/).length).toBeGreaterThan(0)
  expect(api.job).toHaveBeenCalledWith("job-1", "archive")
  expect(api.job).toHaveBeenCalledWith("failed", "archive")
})

it("keeps batch selection in the right lane without changing the current detail", async () => {
  currentSnapshot = {
    ...currentSnapshot,
    jobs: [
      { ...baseJob, id: "first" },
      { ...baseJob, id: "second", title: "另一条记录" },
    ],
  }
  render(
    <WorkspaceProvider>
      <DialogHost />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "批量选择" }))
  const checkbox = screen.getByRole("checkbox", {
    name: "选择记录：另一条记录",
  })
  const row = checkbox.closest(".message-row-wrapper")!
  expect(row.lastElementChild).toContainElement(checkbox)
  const current = document.querySelector('.message-row[aria-current="true"]')
  fireEvent.click(checkbox)
  expect(row).toHaveAttribute("data-selected", "true")
  expect(
    screen.getByRole("checkbox", { name: "全选当前展示的 2 条记录" })
  ).toHaveAttribute("aria-checked", "mixed")
  expect(document.querySelector('.message-row[aria-current="true"]')).toBe(
    current
  )
  expect(api.job).not.toHaveBeenCalled()
})
it("returns keyboard focus to the message row after closing narrow details", async () => {
  vi.stubGlobal(
    "matchMedia",
    vi.fn().mockReturnValue({
      matches: true,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    })
  )
  render(
    <WorkspaceProvider>
      <DialogHost />
    </WorkspaceProvider>
  )
  const row = await screen.findByRole("button", {
    name: new RegExp(baseJob.title),
  })
  fireEvent.click(row)
  expect(await screen.findByRole("dialog", { name: "消息详情" })).toBeVisible()
  fireEvent.keyDown(document.activeElement!, { key: "Escape" })
  await waitFor(() => expect(row).toHaveFocus())
})

it("reloads an old original read-only to recover destinations without triggering playback", async () => {
  currentSnapshot.jobs = [{ ...baseJob, event_ids: ["mail-event"] }]
  currentSnapshot.events = [
    {
      id: "mail-event",
      source_id: baseJob.source_id,
      source: baseJob.source_name,
      source_kind: "mail",
      mail_identity: "fixture-identity",
      title: "Original subject",
      body: "[Text body could not be read]",
      conversation_id: "fixture",
      priority: "normal",
      sensitivity: "normal",
      created_at: baseJob.created_at,
      handled: false,
    },
  ]
  vi.mocked(api.mailOriginal).mockResolvedValue({
    uid: 7,
    subject: "Original subject",
    from: "Team <sender@example.test>",
    date: "2026-10-19",
    body: "Visit [Portal](<https://example.test/Portal?a=1&b=2>)",
  })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "重新读取" }))
  expect(await screen.findByRole("link", { name: "Portal" })).toHaveAttribute(
    "href",
    "https://example.test/Portal?a=1&b=2"
  )
  expect(api.mailOriginal).toHaveBeenCalledWith(baseJob.id, "mail-event")
  expect(api.job).not.toHaveBeenCalled()
  expect(currentSnapshot.events[0].body).toBe("[Text body could not be read]")
})

it("offers immediate recovery during summary backoff and suppresses stale errors while retrying", async () => {
  currentSnapshot.jobs = [
    {
      ...baseJob,
      status: "pending_summary",
      text: "",
      error: "Provider request timed out; it was not automatically retried",
      wait_reason: "summary_retry_scheduled",
      summary_retry: { attempts: 1, attempt_id: null, failure_kind: "timeout" },
    },
  ]
  vi.mocked(api.job).mockImplementation(async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [
        {
          ...currentSnapshot.jobs[0],
          error: null,
          wait_reason: "summary_in_progress",
          summary_retry: {
            attempts: 2,
            attempt_id: "next-attempt",
            failure_kind: null,
          },
        },
      ],
    }
  })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  const retry = await screen.findByRole("button", { name: "重试整理" })
  expect(screen.getByText(/等待自动重试（计划时间/)).toBeVisible()
  expect(screen.queryByText(/未自动重试/)).toBeNull()
  fireEvent.click(retry)
  await waitFor(() => expect(api.job).toHaveBeenCalledWith(baseJob.id, "retry"))
  expect(await screen.findByRole("button", { name: "正在整理" })).toBeDisabled()
  expect(screen.queryByText(/上次失败/)).toBeNull()
  expect(api.job).toHaveBeenCalledTimes(1)
})

it("keeps original read errors visible and recovers the preview without retrying AI", async () => {
  currentSnapshot.jobs = [{ ...baseJob, event_ids: ["read-fixture"] }]
  currentSnapshot.events = [
    {
      id: "read-fixture",
      source_id: baseJob.source_id,
      source: baseJob.source_name,
      source_kind: "mail",
      mail_identity: "read-key",
      title: "Original",
      body: "[Text body could not be read]",
      conversation_id: "fixture",
      priority: "normal",
      sensitivity: "normal",
      created_at: baseJob.created_at,
      handled: false,
    },
  ]
  vi.mocked(api.mailOriginal)
    .mockRejectedValueOnce(new Error("Fixture IMAP read failed"))
    .mockResolvedValue({
      uid: 7,
      subject: "Original",
      from: "Fixture",
      date: "2026-10-21",
      body: "Fresh [Portal](<https://example.test/fresh>)",
    })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "重新读取" }))
  expect(await screen.findByText(/原文操作未完成：/)).toHaveTextContent(
    "Fixture IMAP read failed"
  )
  fireEvent.click(screen.getByRole("button", { name: "重试读取原文" }))
  expect(await screen.findByRole("link", { name: "Portal" })).toHaveAttribute(
    "href",
    "https://example.test/fresh"
  )
  expect(
    screen.getByText("原文已重新读取；本操作不会重新整理或播报。")
  ).toBeVisible()
  expect(screen.queryByText(/原文操作未完成：/)).toBeNull()
  expect(api.job).not.toHaveBeenCalled()
})

it("uses the explicit read-and-reorganize route once and recovers after its failure", async () => {
  currentSnapshot.jobs = [
    {
      ...baseJob,
      status: "failed",
      text: "",
      event_ids: ["recover-fixture"],
      error: "Provider request timed out",
      summary_retry: { attempts: 3, failure_kind: "timeout" },
    },
  ]
  currentSnapshot.events = [
    {
      id: "recover-fixture",
      source_id: baseJob.source_id,
      source: baseJob.source_name,
      source_kind: "mail",
      mail_identity: "recover-key",
      title: "Original",
      body: "[Text body could not be read]",
      conversation_id: "fixture",
      priority: "normal",
      sensitivity: "normal",
      created_at: baseJob.created_at,
      handled: false,
    },
  ]
  const recovery = vi
    .spyOn(api, "recoverMailSummary")
    .mockRejectedValueOnce(new Error("Fixture IMAP failure"))
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  fireEvent.click(
    await screen.findByRole("button", { name: "重新读取并重试整理" })
  )
  expect(await screen.findByText(/原文操作未完成：/)).toHaveTextContent(
    "Fixture IMAP failure"
  )
  let finish!: (
    value: Awaited<ReturnType<typeof api.recoverMailSummary>>
  ) => void
  recovery.mockImplementation(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  const button = screen.getByRole("button", { name: "重新读取并重试整理" })
  fireEvent.click(button)
  fireEvent.click(button)
  await waitFor(() => expect(recovery).toHaveBeenCalledTimes(2))
  currentSnapshot = {
    ...currentSnapshot,
    jobs: [
      {
        ...currentSnapshot.jobs[0],
        status: "pending_summary",
        error: null,
        wait_reason: "summary_queued_after_reload",
        summary_retry: { attempts: 0 },
      },
    ],
  }
  await act(async () => {
    finish({
      uid: 7,
      subject: "Original",
      from: "Fixture",
      date: "2026-10-21",
      body: "Refreshed [Portal](<https://example.test/new>)",
    })
  })
  expect(await screen.findByRole("link", { name: "Portal" })).toHaveAttribute(
    "href",
    "https://example.test/new"
  )
  expect(
    screen.getByText("原文已更新，已在当前记录上安排重新整理。")
  ).toBeVisible()
  expect(screen.queryByText("summary_queued_after_reload")).toBeNull()
  expect(api.job).not.toHaveBeenCalled()
  expect(currentSnapshot.jobs).toHaveLength(1)
  recovery.mockRestore()
})

it("keeps speech available when full translation fails and retries only translation", async () => {
  const content = {
    input_key: "content",
    stage: "ready",
    completed_steps: 3,
    coverage: [
      {
        event_id: "e",
        total_bytes: 10,
        ranges: [[0, 10]] as [number, number][],
        complete: true,
        notes: ["附件及远程图片未读取"],
      },
    ],
    facts: [],
    extended: false,
    translation_state: "failed",
    translation_done: 1,
    translation_total: 3,
    translation_error: "Provider request timed out",
  }
  currentSnapshot.jobs = [
    {
      ...baseJob,
      status: "queued",
      wait_reason: null,
      error: null,
      output_language: "zh",
      event_ids: ["e"],
      content,
    },
  ]
  currentSnapshot.events = [
    {
      id: "e",
      source_id: "mail-1",
      source: "Mailbox",
      source_kind: "mail",
      title: "English source",
      body: "Please review this original English source message.",
      conversation_id: "e",
      priority: "normal",
      sensitivity: "normal",
      created_at: 1,
      handled: false,
    },
  ]
  const retry = vi.spyOn(api, "retryTranslation").mockResolvedValue(undefined)
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  expect(await screen.findByRole("tab", { name: "译文" })).toBeVisible()
  expect(screen.getByRole("button", { name: "现在播放" })).toBeEnabled()
  fireEvent.click(screen.getByRole("button", { name: "重试翻译" }))
  await waitFor(() => expect(retry).toHaveBeenCalledWith(baseJob.id))
  expect(api.job).not.toHaveBeenCalled()
  retry.mockRestore()
})
it("offers checkpoint recovery for an interrupted multi-part utterance", async () => {
  currentSnapshot.jobs = [
    {
      ...baseJob,
      status: "interrupted",
      error: "Interrupted",
      speech: {
        key: "plan",
        next: 1,
        parts: [
          { text: "Done", welcome: false },
          { text: "Pending", welcome: false },
        ],
      },
    },
  ]
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  fireEvent.click(await screen.findByRole("button", { name: "继续未完成片段" }))
  await waitFor(() => expect(api.job).toHaveBeenCalledWith(baseJob.id, "retry"))
})
it.each(["mail", "notification"])(
  "opens complete %s evidence without rereading or replaying",
  async (kind) => {
    const event = {
      id: "proof",
      source_id: "mail-1",
      source: "Mailbox",
      source_kind: kind,
      title: "Original source",
      body: "Please confirm the invoice. Do not pay 500 USD unless approved.",
      conversation_id: "proof",
      priority: "normal",
      sensitivity: "normal",
      created_at: 1,
      handled: false,
    }
    const content = {
      reading: {
        version: "reading-v1",
        key: "proof",
        language: "zh",
        state: "ready",
        points: [
          {
            topic: "付款条件",
            summary: "审批通过前不得付款500美元。",
            evidence: [0],
          },
        ],
      },
      input_key: "proof",
      stage: "ready",
      completed_steps: 1,
      coverage: [],
      facts: [
        {
          event_id: event.id,
          start: 27,
          end: 62,
          quote: "Do not pay 500 USD unless approved.",
          text: "审批通过前不得付款500美元。",
          kind: "condition",
        },
      ],
      extended: false,
      translation_state: "completed",
      translation_done: 1,
      translation_total: 1,
    }
    currentSnapshot.events = [{ ...event, body: "Please confirm…" }]
    currentSnapshot.jobs = [
      {
        ...baseJob,
        event_ids: [event.id],
        output_language: "zh",
        content,
        mail_presentations: [
          {
            event_id: event.id,
            title: "账单",
            sender: "团队",
            body: "请确认账单。",
          },
        ],
      },
    ]
    const prepare = vi.spyOn(api, "prepareReading").mockResolvedValue(undefined)
    const proof = vi.spyOn(api, "summaryEvidence").mockResolvedValue(event)
    render(
      <WorkspaceProvider>
        <InboxPage navigate={() => {}} />
      </WorkspaceProvider>
    )
    fireEvent.click(await screen.findByRole("button", { name: "查看要点" }))
    fireEvent.click(screen.getByText("查看依据"))
    fireEvent.click(screen.getByRole("button", { name: "查看本次整理依据" }))
    if (kind === "mail") {
      await waitFor(() =>
        expect(screen.getByRole("tab", { name: "原文" })).toHaveAttribute(
          "data-state",
          "active"
        )
      )
    }
    expect(await screen.findByText(event.body, { exact: true })).toBeVisible()
    expect(proof).toHaveBeenCalledWith(baseJob.id, event.id)
    expect(api.mailOriginal).not.toHaveBeenCalled()
    expect(api.job).not.toHaveBeenCalled()
    proof.mockRestore()
    prepare.mockRestore()
  }
)
it("keeps healthy source reread absent and renders only nonempty processing information", async () => {
  currentSnapshot.jobs = [
    {
      ...baseJob,
      event_ids: ["healthy"],
      content: {
        input_key: "v",
        stage: "ready",
        completed_steps: 1,
        coverage: [
          {
            event_id: "healthy",
            complete: true,
            total_bytes: 10,
            ranges: [[0, 10]],
            notes: [],
          },
        ],
        facts: [],
        extended: false,
        translation_state: "not_needed",
        translation_done: 0,
        translation_total: 0,
      },
    },
  ]
  currentSnapshot.events = [
    {
      id: "healthy",
      source_id: "mail-1",
      source: "Mailbox",
      source_kind: "mail",
      mail_identity: "readable",
      title: "Readable source",
      body: "这是正常且完整的中文正文内容。",
      conversation_id: "h",
      priority: "normal",
      sensitivity: "normal",
      created_at: 1,
      handled: false,
    },
  ]
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText("这是正常且完整的中文正文内容。")
  expect(screen.queryByText("更多")).toBeNull()
  expect(screen.queryByRole("button", { name: /重新读取/ })).toBeNull()
  expect(screen.queryByText("处理详情")).toBeNull()
  expect(screen.queryByLabelText("处理信息")).toBeNull()
})
it("shows successful play events on the canonical record and keeps active replay from queuing again", async () => {
  currentSnapshot.jobs = [
    {
      ...baseJob,
      status: "completed",
      playback_history: {
        successes: 2,
        earlier_unknown: false,
        last_success: Date.now(),
        completed_times: [Date.now() - 1000, Date.now()],
        active_state: "playing",
      },
    },
  ]
  currentSnapshot.playback = {
    job_id: baseJob.id,
    status: "playing",
    elapsed_ms: 200,
    duration_ms: 1000,
  }
  render(
    <WorkspaceProvider>
      <InboxPage history navigate={() => {}} />
    </WorkspaceProvider>
  )
  expect(await screen.findByText(/^已播报 2 次/)).toBeVisible()
  expect(screen.getByRole("button", { name: "正在重播" })).toBeDisabled()
  expect(screen.queryByText(/重播 ·/)).toBeNull()
  expect(currentSnapshot.jobs).toHaveLength(1)
})

function pagedSnapshot() {
  currentSnapshot = {
    ...currentSnapshot,
    query_contract: "paged-v1",
    jobs: [],
    events: [],
    counts: { unspoken: 70, queued: 70, total: 70 },
  }
}
function row(id: string, title: string): Job {
  return {
    ...baseJob,
    id,
    title,
    detail_loaded: false,
    member_count: 1,
    original_text: "",
    event_ids: [],
  }
}
function detail(job: Job) {
  return {
    job: {
      ...job,
      detail_loaded: true,
      original_text: "Visible original for " + job.id,
    },
    events: [],
    events_next: null,
    original_next: null,
    revision: job.updated_at,
  }
}
it("loads message pages while requesting bodies only for the selected record", async () => {
  pagedSnapshot()
  const first = row("first", "First paged record"),
    second = row("second", "Second paged record")
  vi.mocked(api.messages)
    .mockResolvedValueOnce({
      items: [first],
      next: [first.created_at, first.id],
    })
    .mockResolvedValueOnce({ items: [second], next: null })
  vi.mocked(api.messageDetail).mockImplementation(async (id) =>
    detail(id === "first" ? first : second)
  )
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  await waitFor(() => expect(api.messageDetail).toHaveBeenCalledWith("first"))
  expect(api.messageDetail).not.toHaveBeenCalledWith("second")
  fireEvent.click(await screen.findByRole("button", { name: "加载更多" }))
  await screen.findByText("Second paged record")
  expect(api.messages).toHaveBeenLastCalledWith(
    expect.objectContaining({
      view: "pending",
      before: [first.created_at, first.id],
    })
  )
  fireEvent.click(
    document.querySelector<HTMLButtonElement>(
      ".message-row-wrapper:last-child .message-row"
    )!
  )
  await waitFor(() =>
    expect(
      document.querySelector(".message-detail .detail-heading")
    ).toHaveTextContent("Second paged record")
  )
})
it("ignores a late detail response after selection changes", async () => {
  pagedSnapshot()
  const first = row("slow", "Slow record"),
    second = row("current", "Current record")
  vi.mocked(api.messages).mockResolvedValue({
    items: [first, second],
    next: null,
  })
  let complete!: (value: ReturnType<typeof detail>) => void
  vi.mocked(api.messageDetail).mockImplementation((id) =>
    id === "slow"
      ? new Promise((resolve) => {
          complete = resolve
        })
      : Promise.resolve(detail(second))
  )
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  await waitFor(() => expect(api.messageDetail).toHaveBeenCalledWith("slow"))
  fireEvent.click(
    document.querySelector(".message-row-wrapper:last-child .message-row")!
  )
  await waitFor(() =>
    expect(
      document.querySelector(".message-detail .detail-heading")
    ).toHaveTextContent("Current record")
  )
  await act(async () => complete(detail(first)))
  expect(
    document.querySelector(".message-detail .detail-heading")
  ).toHaveTextContent("Current record")
})
it("queries original members incrementally and never places them in the shared snapshot", async () => {
  pagedSnapshot()
  const first = row("group", "Grouped record")
  const event = {
    id: "member-one",
    source_id: "mail-1",
    source: "Fixture",
    title: "Original one",
    body: "First source body",
    conversation_id: "",
    priority: "normal",
    sensitivity: "normal",
    created_at: first.created_at,
    handled: false,
  }
  vi.mocked(api.messages).mockResolvedValue({ items: [first], next: null })
  vi.mocked(api.messageDetail).mockResolvedValue({
    ...detail(first),
    events: [event],
    events_next: 1,
  })
  vi.mocked(api.messageEvents).mockResolvedValue({
    events: [
      {
        ...event,
        id: "member-two",
        title: "Original two",
        body: "Second source body",
      },
    ],
    presentations: [],
    next: null,
  })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  fireEvent.click(
    await screen.findByRole("button", { name: "加载更多原始消息" })
  )
  await waitFor(() =>
    expect(api.messageEvents).toHaveBeenCalledWith("group", 1, first.updated_at)
  )
  expect(currentSnapshot.events).toEqual([])
  expect(await screen.findByText("Original two")).toBeVisible()
})

it("keeps an explicitly selected detail when new records displace its list page", async () => {
  pagedSnapshot()
  const first = row("first", "First"),
    selected = row("selected", "Pinned reading context"),
    newer = row("newer", "New arrival")
  let invalidated!: (change?: { resource?: string }) => void
  vi.mocked(api.onChanged).mockImplementationOnce((callback) => {
    invalidated = callback
    return Promise.resolve(() => {})
  })
  vi.mocked(api.messages)
    .mockResolvedValueOnce({ items: [first, selected], next: [1, "next"] })
    .mockResolvedValue({ items: [newer], next: [1, "next"] })
  vi.mocked(api.messageDetail).mockImplementation(async (id) =>
    detail(id === "selected" ? selected : id === "first" ? first : newer)
  )
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText("Pinned reading context")
  fireEvent.click(
    Array.from(document.querySelectorAll(".message-row")).find((button) =>
      button.textContent?.includes("Pinned reading context")
    )!
  )
  await waitFor(() =>
    expect(
      document.querySelector(".message-detail .detail-heading")
    ).toHaveTextContent("Pinned reading context")
  )
  act(() => invalidated({ resource: "workspace" }))
  await screen.findByText("New arrival")
  expect(
    document.querySelector(".message-detail .detail-heading")
  ).toHaveTextContent("Pinned reading context")
})

it("keeps a loaded empty inbox visible during background refreshes", async () => {
  pagedSnapshot()
  let changed!: (change?: { resource?: string }) => void
  vi.mocked(api.onChanged).mockImplementationOnce((callback) => {
    changed = callback
    return Promise.resolve(() => {})
  })
  vi.mocked(api.messages).mockResolvedValue({ items: [], next: null })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  await screen.findByText("现在没有待播消息")
  await waitFor(() => expect(api.messages).toHaveBeenCalledTimes(1))
  let finish!: (value: { items: Job[]; next: null }) => void
  vi.mocked(api.messages).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  act(() => changed({ resource: "workspace" }))
  await waitFor(() => expect(api.messages).toHaveBeenCalledTimes(2))
  expect(screen.getByText("现在没有待播消息")).toBeVisible()
  expect(screen.queryByText("正在读取消息…")).toBeNull()
  await act(async () => finish({ items: [], next: null }))
})

it("does not reload message content for runtime-only updates", async () => {
  pagedSnapshot()
  let changed!: (change?: { resource?: string }) => void
  vi.mocked(api.onChanged).mockImplementationOnce((callback) => {
    changed = callback
    return Promise.resolve(() => {})
  })
  vi.mocked(api.messages).mockResolvedValue({ items: [], next: null })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  await waitFor(() => expect(api.messages).toHaveBeenCalledTimes(1))
  const calls = vi.mocked(api.snapshot).mock.calls.length
  act(() => changed({ resource: "runtime" }))
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(calls + 1))
  expect(api.messages).toHaveBeenCalledTimes(1)
  expect(screen.getByText("现在没有待播消息")).toBeVisible()
})

it("keeps expanded original members when an unchanged detail refreshes", async () => {
  pagedSnapshot()
  const job = row("expanded", "Expanded record")
  let changed!: (change?: { resource?: string }) => void
  vi.mocked(api.onChanged).mockImplementationOnce((callback) => {
    changed = callback
    return Promise.resolve(() => {})
  })
  vi.mocked(api.messages).mockResolvedValue({ items: [job], next: null })
  vi.mocked(api.messageDetail).mockResolvedValue({
    ...detail(job),
    events: [
      {
        id: "first-original",
        source_id: "mail-1",
        source: "Fixture",
        title: "First original",
        body: "First body",
        conversation_id: "",
        priority: "normal",
        sensitivity: "normal",
        created_at: job.created_at,
        handled: false,
      },
    ],
    events_next: 1,
  })
  vi.mocked(api.messageEvents).mockResolvedValue({
    events: [
      {
        id: "extra",
        source_id: "mail-1",
        source: "Fixture",
        title: "Expanded original",
        body: "Expanded body",
        conversation_id: "",
        priority: "normal",
        sensitivity: "normal",
        created_at: job.created_at,
        handled: false,
      },
    ],
    presentations: [],
    next: null,
  })
  render(
    <WorkspaceProvider>
      <InboxPage navigate={() => {}} />
    </WorkspaceProvider>
  )
  fireEvent.click(
    await screen.findByRole("button", { name: "加载更多原始消息" })
  )
  await screen.findByText("Expanded original")
  act(() => changed({ resource: "workspace" }))
  await waitFor(() => expect(api.messageDetail).toHaveBeenCalledTimes(2))
  expect(screen.getByText("Expanded original")).toBeVisible()
  expect(screen.queryByRole("button", { name: "加载更多原始消息" })).toBeNull()
})

it("keeps notification originals chronological and disables body playback in sender-only mode", async () => {
  const event = (id: string, created_at: number, body: string) => ({
    id,
    source_id: "notification",
    source: "微信",
    source_kind: "notification",
    title: "Alice",
    body,
    conversation_id: "Alice",
    priority: "normal",
    sensitivity: "normal",
    created_at,
    handled: false,
  })
  currentSnapshot = {
    ...currentSnapshot,
    sources: [
      {
        id: "notification",
        name: "微信",
        kind: "notification",
        enabled: true,
        summary_enabled: true,
        sensitivity: "normal",
        token_hint: null,
        created_at: 1,
        config: { bundle_id: "com.tencent.xinWeChat", sender_only: true },
      },
    ],
    jobs: [
      {
        ...baseJob,
        source_id: "notification",
        source_name: "微信",
        title: "Alice",
        text: "微信收到来自Alice的2条新消息。",
        original_text: "Local bodies",
        event_ids: ["late", "early"],
        summary_mode: "notification_sender",
      },
    ],
    events: [
      event("late", 2000, "Later local body"),
      event("early", 1000, "Earlier local body"),
    ],
  }
  render(
    <WorkspaceProvider>
      <DialogHost />
    </WorkspaceProvider>
  )
  expect(await screen.findByRole("button", { name: "播放原文" })).toBeDisabled()
  expect(screen.getByText("仅播报发件人")).toBeVisible()
  const originals = Array.from(
    document.querySelectorAll("[data-original-event]")
  )
  expect(
    originals.map((node) => node.getAttribute("data-original-event"))
  ).toEqual(["early", "late"])
  expect(screen.getByRole("heading", { name: "微信 · Alice" })).toBeVisible()
  expect(screen.queryByRole("heading", { name: "Alice" })).toBeNull()
  expect(document.querySelector(".message-row-title")?.textContent).toBe(
    "微信 · Alice"
  )
  for (const original of originals) {
    expect(original.tagName).toBe("LI")
    expect(original.querySelector("time")).toHaveAttribute("datetime")
    expect(original.textContent).not.toContain("Alice")
    expect(original.textContent).not.toContain("微信")
  }
  expect(screen.getByText("Earlier local body")).toBeVisible()
  expect(screen.getByText("Later local body")).toBeVisible()
  expect(api.job).not.toHaveBeenCalled()
})

it("does not offer stale body narration after a notification source becomes sender-only", async () => {
  currentSnapshot = {
    ...currentSnapshot,
    sources: [
      {
        id: baseJob.source_id,
        name: "微信",
        kind: "notification",
        enabled: true,
        summary_enabled: true,
        sensitivity: "normal",
        token_hint: null,
        created_at: 1,
        config: { sender_only: true },
      },
    ],
    jobs: [{ ...baseJob, summary_mode: "ai", source_name: "微信" }],
  }
  render(
    <WorkspaceProvider>
      <DialogHost />
    </WorkspaceProvider>
  )
  expect(await screen.findByRole("button", { name: "现在播放" })).toBeDisabled()
  expect(screen.getByRole("button", { name: "播放原文" })).toBeDisabled()
  expect(api.job).not.toHaveBeenCalled()
})

it("allows safe private return briefing playback and shows compact source-aware originals", async () => {
  currentSnapshot.sources = [
    {
      id: "chat",
      name: "微信",
      kind: "notification",
      enabled: true,
      summary_enabled: false,
      sensitivity: "normal",
      token_hint: null,
      created_at: 1,
      config: { sender_only: true },
    },
  ]
  currentSnapshot.jobs = [
    {
      ...baseJob,
      source_id: "local-ui",
      source_name: "ORIS",
      kind: "briefing",
      title: "返回简报 · 2 条消息",
      summary_mode: "timeline",
      mail_presentations: [
        {
          event_id: "two",
          title: "Single translated subject",
          sender: "Source",
          body: "Translation",
        },
      ],
      output_language: "zh",
      text: "10:00，微信收到来自Alice的1条新消息。",
      wait_reason: null,
      event_ids: ["one", "two"],
    },
  ]
  currentSnapshot.events = ["one", "two"].map((id, index) => ({
    id,
    source_id: "chat",
    source: "微信",
    source_kind: "notification",
    title: index ? "Bob" : "Alice",
    body: "Local original",
    conversation_id: id,
    priority: "normal",
    sensitivity: "normal",
    created_at: 1780000000000 + index,
    handled: false,
  }))
  render(
    <WorkspaceProvider>
      <DialogHost />
    </WorkspaceProvider>
  )
  expect(await screen.findByRole("button", { name: "现在播放" })).toBeEnabled()
  expect(screen.queryByRole("button", { name: "播放原文" })).toBeNull()
  expect(screen.getByText("返回简报 · 按时间播报")).toBeVisible()
  expect(
    screen.getByRole("heading", { name: "返回简报 · 2 条消息" })
  ).toBeVisible()
  expect(document.querySelector(".message-row-title")?.textContent).toBe(
    "返回简报 · 2 条消息"
  )
  expect(screen.getByText("微信 · Alice")).toBeVisible()
  expect(screen.getByText("微信 · Bob")).toBeVisible()
  expect(api.job).not.toHaveBeenCalled()
})
