import { expect, it } from "vitest"
import { smsAccessPresentation } from "./sms-access"
it("shows authorization only for denied access, never for unrelated availability states", () => {
  expect(
    smsAccessPresentation({ available: false, status: "permission_required" })
      .authorize
  ).toBe(true)
  for (const status of [
    "unchecked",
    "read_error",
    "not_found",
    "unsupported_schema",
    "needs_ai",
    "watching",
  ])
    expect(
      smsAccessPresentation({ available: status === "watching", status })
        .authorize
    ).toBe(false)
  expect(
    smsAccessPresentation({ available: true, status: "watching" }).detail
  ).toContain("同步需单独开启")
  expect(smsAccessPresentation({ available: false }, true).authorize).toBe(
    false
  )
})
