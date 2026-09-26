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
    render(<WorkspaceProvider><DialogHost /></WorkspaceProvider>)
    fireEvent.click(await screen.findByRole("button", { name: "播放原文" }))
    await waitFor(() => expect(api.job).toHaveBeenCalledWith("job-1", "play_original"))
  })
  it("does not offer original-text playback for aggregated briefings", async () => {
    currentSnapshot = {
      ...currentSnapshot,
      jobs: [{ ...baseJob, kind: "briefing" }],
    }
    render(<WorkspaceProvider><DialogHost /></WorkspaceProvider>)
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
    await waitFor(() =>
      expect(api.job).toHaveBeenCalledWith("job-1", "play")
    )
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
