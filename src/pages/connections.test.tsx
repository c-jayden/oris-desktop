// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, previewSnapshot } from "@/lib/api"
import { WorkspaceProvider } from "@/lib/workspace"
import { ConnectionsPage } from "./connections"
vi.mock("@/lib/api", async (original) => {
  const actual = await original<typeof import("@/lib/api")>()
  return {
    ...actual,
    desktopAvailable: () => false,
    api: {
      ...actual.api,
      snapshot: vi.fn(),
      onChanged: vi.fn().mockResolvedValue(() => {}),
      notificationApps: vi
        .fn()
        .mockResolvedValue([{ name: "日历", bundle_id: "com.apple.iCal" }]),
    },
  }
})
beforeEach(() => {
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
  vi.mocked(api.snapshot).mockResolvedValue({ ...previewSnapshot, sources: [] })
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})
it("uses the same three tabs for guided setup", async () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="choose" />
    </WorkspaceProvider>
  )
  expect(screen.getByRole("tab", { name: "系统通知" })).toBeVisible()
  expect(screen.getByRole("tab", { name: "邮箱" })).toBeVisible()
  expect(screen.getByRole("tab", { name: "应用与 AI" })).toBeVisible()
})
it("selects notification apps without requiring a name or bundle ID", async () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  fireEvent.click(await screen.findByRole("button", { name: "日历" }))
  expect(screen.getByRole("button", { name: "保存来源" })).toBeEnabled()
  expect(screen.queryByLabelText("来源名称")).toBeNull()
  expect(screen.getByLabelText("手动填写应用标识")).not.toBeVisible()
  expect(screen.getByText("已选择：日历")).toBeVisible()
})
it("does not require an environment variable for a directly entered mail password", () => {
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="mail" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  expect(screen.getByLabelText("授权码或应用密码")).toBeVisible()
  expect(screen.queryByLabelText(".env 授权码变量")).toBeNull()
})

it("does not mix raw notification identifiers into the application picker", async () => {
  vi.mocked(api.snapshot).mockResolvedValue({
    ...previewSnapshot,
    sources: [],
    diagnostics: {
      ...previewSnapshot.diagnostics,
      notification_access: {
        apps: [{ bundle_id: "helper.123", name: "230313mzl4w4u92" }],
      },
    },
  })
  render(
    <WorkspaceProvider>
      <ConnectionsPage initialSection="notification" />
    </WorkspaceProvider>
  )
  fireEvent.click(screen.getByRole("button", { name: "添加" }))
  expect(await screen.findByRole("button", { name: "日历" })).toBeVisible()
  expect(screen.queryByRole("button", { name: "230313mzl4w4u92" })).toBeNull()
})

it.each(["notification", "mail", "webhook"])(
  "keeps just one add action on the %s page",
  async (section) => {
    render(
      <WorkspaceProvider>
        <ConnectionsPage initialSection={section} />
      </WorkspaceProvider>
    )
    expect(screen.getAllByRole("button", { name: /添加/ })).toHaveLength(1)
    expect(screen.queryByRole("button", { name: "添加来源" })).toBeNull()
  }
)
