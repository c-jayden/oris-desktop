import { expect, it } from "vitest"
import { notificationAccessMessage } from "./notification-access"
it("does not turn unavailable or unsupported storage into a permission claim", () => {
  expect(
    notificationAccessMessage({
      database_status: "unsupported_schema",
      message: "Grant Full Disk Access",
    })
  ).toContain("并非权限不足")
  expect(notificationAccessMessage({ database_status: "not_found" })).toContain(
    "未找到通知数据库"
  )
  expect(
    notificationAccessMessage({ database_status: "permission_required" })
  ).toContain("退出并重新打开应用")
  expect(
    notificationAccessMessage({
      status: "unknown",
      message: "RAW ENGLISH ERROR",
    })
  ).not.toContain("RAW")
})

it("keeps guidance concise without turning other failures into an authorization request", () => {
  for (const state of [
    "permission_required",
    "unsupported_schema",
    "not_found",
    "read_error",
    "banner_only",
    "unknown",
  ]) {
    const message = notificationAccessMessage({
      database_status: state,
      accessibility: true,
    })
    expect(message.length).toBeLessThan(70)
    if (state !== "permission_required")
      expect(message).not.toContain("允许 ORIS")
  }
})
