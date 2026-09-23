// @vitest-environment jsdom
// Exercise the real editor and shared state so the one-time token cannot be lost.
import { useState } from "react"
import { afterEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot, type Snapshot, type Source } from "./api"
import { WorkspaceProvider, useWorkspace } from "./workspace"
import { useSetupNavigation } from "./setup-navigation"
import { ConnectionsPage } from "@/pages/connections"
vi.mock("./api", async (original) => {
  const actual = await original<typeof import("./api")>()
  return {
    ...actual,
    desktopAvailable: () => false,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      onChanged: vi.fn().mockResolvedValue(() => {}),
      createSource: vi.fn(),
      saveSource: vi.fn(),
    },
  }
})
function Flow() {
  const ws = useWorkspace()
  const [blocked, setBlocked] = useState(false)
  const nav = useSetupNavigation(
    ws.snapshot,
    ws.pending,
    ws.actionCompletion,
    blocked
  )
  return nav.route.page === "inbox" ? (
    <button onClick={() => nav.startSetup(2)}>引导首页</button>
  ) : (
    <ConnectionsPage initialSection="webhook" onBlockingChange={setBlocked} />
  )
}
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})
it("returns after the user closes the newly created token dialog, not before", async () => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  let snapshot: Snapshot = {
    ...previewSnapshot,
    sources: [],
    diagnostics: { ...previewSnapshot.diagnostics, api_running: true },
  }
  const source: Source = {
    id: "new",
    name: "Test app",
    kind: "webhook",
    enabled: false,
    sensitivity: "private",
    summary_enabled: false,
    token_hint: "test",
    config: {},
    created_at: 0,
  }
  vi.mocked(api.snapshot).mockImplementation(async () => snapshot)
  vi.mocked(api.createSource).mockResolvedValue({
    source,
    token: "test-only-token",
  })
  vi.mocked(api.saveSource).mockImplementation(async (saved) => {
    snapshot = { ...snapshot, sources: [saved] }
    return saved
  })
  render(
    <WorkspaceProvider>
      <Flow />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "引导首页" }))
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  fireEvent.change(screen.getByLabelText("来源名称"), {
    target: { value: "Test app" },
  })
  fireEvent.click(screen.getByRole("button", { name: "保存来源" }))
  expect(
    await screen.findByRole("dialog", { name: "保存这个访问令牌" })
  ).toBeInTheDocument()
  expect(screen.queryByRole("button", { name: "引导首页" })).toBeNull()
  fireEvent.click(screen.getByRole("button", { name: "已保存" }))
  await waitFor(() =>
    expect(screen.getByRole("button", { name: "引导首页" })).toBeInTheDocument()
  )
})
