// @vitest-environment jsdom
// Check feedback policy without contacting native services.
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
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
    },
  }
})
function Controls() {
  const { saveSettings } = useWorkspace()
  return (
    <>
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
