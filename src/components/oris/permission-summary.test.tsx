// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { cleanup, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import type { PermissionReport } from "@/lib/api"
import { PermissionList } from "./permission-gate"
let state: {
  report: PermissionReport | null
  checked: boolean
  checking: boolean
  preview: boolean
  pendingAction: null
  request: ReturnType<typeof vi.fn>
}
vi.mock("@/lib/permissions", () => ({ usePermissions: () => state }))
beforeEach(() => {
  state = {
    report: {
      full_disk_detail: "",
      camera: "authorized",
      accessibility: true,
      input_monitoring: true,
      full_disk_access: "authorized",
    },
    checked: true,
    checking: false,
    preview: false,
    pendingAction: null,
    request: vi.fn(),
  }
})
afterEach(cleanup)
it("shows all granted permissions in one compact summary without action rows", () => {
  const { container } = render(<PermissionList platform="macos" />)
  expect(
    screen.getByRole("list", { name: "已授权权限" }).children
  ).toHaveLength(4)
  expect(screen.getByLabelText("输入监控已授权")).toBeVisible()
  expect(screen.queryByText("已就绪")).toBeNull()
  expect(container.querySelectorAll(".permission-setup-row")).toHaveLength(0)
  expect(screen.queryByRole("button")).toBeNull()
  expect(state.request).not.toHaveBeenCalled()
})
it("keeps unknown, restricted and unavailable permissions actionable or explicitly disabled", () => {
  state.report = {
    full_disk_detail: "",
    camera: "restricted",
    accessibility: true,
    input_monitoring: false,
    full_disk_access: "unavailable",
  }
  const { container } = render(<PermissionList platform="macos" />)
  expect(container.querySelectorAll(".permission-setup-row")).toHaveLength(3)
  expect(screen.getByText("系统限制")).toBeVisible()
  expect(screen.getByText("当前无法核验")).toBeVisible()
  expect(screen.getByRole("button", { name: "打开摄像头设置" })).toBeEnabled()
  expect(
    screen.getByRole("button", { name: "打开完全磁盘访问设置" })
  ).toBeDisabled()
  expect(
    screen.getByRole("list", { name: "已授权权限" }).children
  ).toHaveLength(1)
  expect(screen.queryByLabelText("输入监控已授权")).toBeNull()
})
it("retains previous results during refresh, clears them after failure, and never trusts preview grants", () => {
  const view = render(<PermissionList />)
  state.checking = true
  view.rerender(<PermissionList />)
  expect(screen.getByRole("status")).toHaveTextContent("正在重新检查")
  expect(screen.getByRole("list", { name: "已授权权限" })).toBeVisible()
  state.report = null
  state.checking = false
  view.rerender(<PermissionList />)
  expect(screen.queryByRole("list", { name: "已授权权限" })).toBeNull()
  expect(screen.getAllByText("待核验")).toHaveLength(4)
  state.report = {
    full_disk_detail: "",
    camera: "authorized",
    accessibility: true,
    input_monitoring: true,
    full_disk_access: "authorized",
  }
  state.preview = true
  view.rerender(<PermissionList />)
  expect(screen.queryByRole("list", { name: "已授权权限" })).toBeNull()
  expect(screen.getAllByText("预览 · 未核验")).toHaveLength(4)
})
it("uses only platform-visible permissions for the compact summary", () => {
  state.report = {
    full_disk_detail: "",
    camera: "authorized",
    accessibility: false,
    input_monitoring: false,
    full_disk_access: "not_required",
  }
  render(<PermissionList platform="windows" />)
  expect(
    screen.getByRole("list", { name: "已授权权限" }).children
  ).toHaveLength(1)
  expect(screen.queryByText("完全磁盘访问")).toBeNull()
})

it("keeps the four guided rows stable when only the service disk probe is denied", () => {
  state.report = {
    ...state.report!,
    full_disk_access: "denied",
    full_disk_detail: "diagnostic only",
  }
  const { container } = render(<PermissionList platform="macos" guided />)
  expect(container.querySelectorAll(".permission-row")).toHaveLength(4)
  expect(container.querySelectorAll(".guided-granted")).toHaveLength(3)
  expect(
    screen.getByRole("button", { name: "打开完全磁盘访问设置" })
  ).toBeEnabled()
  expect(screen.getByText("用于通知和短信。当前后台访问受限。")).toBeVisible()
  expect(screen.queryByText("diagnostic only")).toBeNull()
})
