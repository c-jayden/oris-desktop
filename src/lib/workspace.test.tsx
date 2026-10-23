// @vitest-environment jsdom
// Check feedback policy without contacting native services.
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  act,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot } from "@/lib/api"
import { WorkspaceProvider, useWorkspace } from "./workspace"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: () => false,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      settings: vi.fn(),
      onChanged: vi.fn().mockResolvedValue(() => {}),
      onQuitFailed: vi.fn().mockResolvedValue(() => {}),
    },
  }
})
function Controls() {
  const { saveSettings, setFeedbackContext } = useWorkspace()
  return (
    <>
      <button onClick={() => setFeedbackContext("another-page")}>换页</button>
      <button onClick={() => void saveSettings({ quiet: true })}>切换</button>
      <button
        onClick={() =>
          void saveSettings({ retention_days: 7 }, "保留天数已保存")
        }
      >
        保存
      </button>
    </>
  )
}
beforeEach(() => {
  vi.mocked(api.snapshot).mockResolvedValue(previewSnapshot)
  vi.mocked(api.settings).mockResolvedValue(previewSnapshot.settings)
})

it("clears the previous page error and suppresses a late failure from that page", async () => {
  vi.mocked(api.settings).mockRejectedValueOnce(new Error("旧页面错误"))
  const view = render(
    <WorkspaceProvider>
      <Controls />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByText("切换"))
  await waitFor(() =>
    expect(document.querySelector(".feedback-toast")).toHaveTextContent(
      "旧页面错误"
    )
  )
  fireEvent.click(screen.getByText("换页"))
  await waitFor(() =>
    expect(document.querySelector(".feedback-toast")).toBeNull()
  )
  view.unmount()

  let rejectRequest!: (error: Error) => void
  vi.mocked(api.settings).mockImplementationOnce(
    () =>
      new Promise((_, reject) => {
        rejectRequest = reject
      })
  )
  render(
    <WorkspaceProvider>
      <Controls />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByText("切换"))
  fireEvent.click(screen.getByText("换页"))
  await act(async () => {
    rejectRequest(new Error("晚到的旧页面错误"))
  })
  expect(document.querySelector(".feedback-toast")).toBeNull()
  vi.mocked(api.settings).mockRejectedValueOnce(new Error("新页面错误"))
  fireEvent.click(screen.getByText("切换"))
  await waitFor(() =>
    expect(document.querySelector(".feedback-toast")).toHaveTextContent(
      "新页面错误"
    )
  )
})
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})
it("saves switches silently", async () => {
  render(
    <WorkspaceProvider>
      <Controls />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByText("切换"))
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(2))
  expect(document.querySelector(".feedback-toast")).toBeNull()
})
it("shows explicit save feedback in a portal", async () => {
  const { container } = render(
    <WorkspaceProvider>
      <Controls />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByText("保存"))
  await waitFor(() =>
    expect(document.querySelector(".feedback-toast")).toHaveTextContent(
      "保留天数已保存"
    )
  )
  expect(container.querySelector(".feedback-toast")).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "关闭提示" }))
  await waitFor(() =>
    expect(document.querySelector(".feedback-toast")).toBeNull()
  )
})
it("still reports switch failures", async () => {
  vi.mocked(api.settings).mockRejectedValueOnce(new Error("保存失败"))
  render(
    <WorkspaceProvider>
      <Controls />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByText("切换"))
  await waitFor(() =>
    expect(document.querySelector(".feedback-toast")).toHaveAttribute(
      "data-error",
      "true"
    )
  )
  expect(document.querySelector(".feedback-toast")).toHaveTextContent(
    "保存失败"
  )
})

function Preferences() {
  const { snapshot, saveSettings, ready } = useWorkspace()
  return (
    <>
      <output data-testid="prefs">
        {ready
          ? `${snapshot.settings.theme}|${snapshot.settings.salutation}`
          : "loading"}
      </output>
      <button onClick={() => void saveSettings({ theme: "dark" })}>Dark</button>
      <button onClick={() => void saveSettings({ theme: "light" })}>
        Light
      </button>
      <button onClick={() => void saveSettings({ salutation: "Jayden" })}>
        Name
      </button>
    </>
  )
}
it("serializes optimistic writes, keeps newer intent and rolls back a failed field only", async () => {
  let stored: typeof previewSnapshot.settings = {
    ...previewSnapshot.settings,
    theme: "system",
    salutation: "Original",
  }
  vi.mocked(api.snapshot).mockImplementation(async () => ({
    ...previewSnapshot,
    settings: stored,
  }))
  const settle: Array<{
    resolve: (value: typeof stored) => void
    reject: (error: Error) => void
  }> = []
  vi.mocked(api.settings).mockImplementation(
    () => new Promise((resolve, reject) => settle.push({ resolve, reject }))
  )
  render(
    <WorkspaceProvider>
      <Preferences />
    </WorkspaceProvider>
  )
  await waitFor(() =>
    expect(screen.getByTestId("prefs")).toHaveTextContent("system|Original")
  )
  fireEvent.click(screen.getByText("Dark"))
  fireEvent.click(screen.getByText("Light"))
  fireEvent.click(screen.getByText("Name"))
  expect(screen.getByTestId("prefs")).toHaveTextContent("light|Jayden")
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(1))
  await act(async () => settle[0].reject(new Error("first failed")))
  expect(screen.getByTestId("prefs")).toHaveTextContent("light|Jayden")
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(2))
  // The committed server response is followed by the latest snapshot.
  stored = { ...stored, theme: "light" }
  await act(async () => settle[1].resolve(stored))
  await waitFor(() => expect(api.settings).toHaveBeenCalledTimes(3))
  await act(async () => settle[2].reject(new Error("name failed")))
  expect(screen.getByTestId("prefs")).toHaveTextContent("light|Original")
  expect(document.querySelector(".feedback-toast")).toHaveTextContent(
    "偏好未保存"
  )
  expect(vi.mocked(api.settings).mock.calls.map((call) => call[0])).toEqual([
    { theme: "dark" },
    { theme: "light" },
    { salutation: "Jayden" },
  ])
})

function ConnectionProbe() {
  const { snapshot, ready, refresh } = useWorkspace()
  return (
    <>
      <output data-testid="connection">{`${ready}|${snapshot.jobs.length}|${snapshot.sources.length}`}</output>
      <button onClick={() => void refresh()}>Reload connection</button>
    </>
  )
}
it("clears cached business content when an unprotected service connection fails", async () => {
  const fixture = {
    ...previewSnapshot,
    history_lock: {
      ...previewSnapshot.history_lock,
      enabled: false,
      locked: false,
    },
    jobs: [{ id: "private-evidence" } as (typeof previewSnapshot.jobs)[number]],
    sources: [
      { id: "private-source" } as (typeof previewSnapshot.sources)[number],
    ],
  }
  vi.mocked(api.snapshot).mockResolvedValueOnce(fixture)
  render(
    <WorkspaceProvider>
      <ConnectionProbe />
    </WorkspaceProvider>
  )
  await waitFor(() =>
    expect(screen.getByTestId("connection")).toHaveTextContent("true|1|1")
  )
  vi.mocked(api.snapshot).mockRejectedValueOnce(
    new Error("Service unavailable")
  )
  fireEvent.click(screen.getByText("Reload connection"))
  await waitFor(() =>
    expect(screen.getByTestId("connection")).toHaveTextContent("false|0|0")
  )
})

it("subscribes before the initial query so startup invalidations cannot be lost", async () => {
  let subscribed!: (remove: () => void) => void
  vi.mocked(api.onChanged).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        subscribed = resolve
      })
  )
  render(
    <WorkspaceProvider>
      <ConnectionProbe />
    </WorkspaceProvider>
  )
  expect(api.snapshot).not.toHaveBeenCalled()
  await act(async () => {
    subscribed(() => {})
  })
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(1))
})

it("coalesces a burst of resource invalidations without losing the content change", async () => {
  let changed!: (event?: { resource?: string }) => void
  vi.mocked(api.onChanged).mockImplementationOnce((callback) => {
    changed = callback
    return Promise.resolve(() => {})
  })
  render(
    <WorkspaceProvider>
      <ConnectionProbe />
    </WorkspaceProvider>
  )
  await waitFor(() => expect(api.snapshot).toHaveBeenCalledTimes(1))
  await act(async () => {
    changed({ resource: "runtime" })
    changed({ resource: "workspace" })
    changed({ resource: "runtime" })
    await new Promise((resolve) => setTimeout(resolve, 150))
  })
  expect(api.snapshot).toHaveBeenCalledTimes(2)
})

it("retains a content invalidation when a newer runtime refresh wins the race", async () => {
  let changed!: (change?: { resource?: string }) => void
  vi.mocked(api.onChanged).mockImplementationOnce((callback) => {
    changed = callback
    return Promise.resolve(() => {})
  })
  function VersionProbe() {
    const { contentVersion } = useWorkspace()
    return <output data-testid="version">{contentVersion}</output>
  }
  render(
    <WorkspaceProvider>
      <VersionProbe />
    </WorkspaceProvider>
  )
  await waitFor(() =>
    expect(screen.getByTestId("version")).toHaveTextContent("1")
  )
  let slow!: (value: typeof previewSnapshot) => void
  vi.mocked(api.snapshot).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        slow = resolve
      })
  )
  act(() => changed({ resource: "workspace" }))
  await waitFor(() => expect(slow).toBeDefined())
  act(() => changed({ resource: "runtime" }))
  await waitFor(() =>
    expect(screen.getByTestId("version")).toHaveTextContent("2")
  )
  await act(async () => slow(previewSnapshot))
  expect(screen.getByTestId("version")).toHaveTextContent("2")
})

it("reports a failed application quit and removes the listener on unmount", async () => {
  let failed!: (error: string) => void
  const unlisten = vi.fn()
  vi.mocked(api.onQuitFailed).mockImplementationOnce((callback) => {
    failed = callback
    return Promise.resolve(unlisten)
  })
  const view = render(
    <WorkspaceProvider>
      <ConnectionProbe />
    </WorkspaceProvider>
  )
  await waitFor(() => expect(failed).toBeDefined())
  act(() => failed("Executor exists but control is unavailable"))
  expect(document.querySelector(".feedback-toast")).toHaveTextContent(
    "无法退出 ORIS，请重试"
  )
  view.unmount()
  expect(unlisten).toHaveBeenCalledTimes(1)
})
