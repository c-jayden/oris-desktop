import { expect, it } from "vitest"
import { mailLocalTime, visibleDeadline } from "./mail-presentation"
it("formats trustworthy mail dates in local time without inventing a timezone", () => {
  expect(
    mailLocalTime("Thu, 15 Oct 2026 04:29:39 +0000", "Asia/Shanghai")
  ).toContain("12:29")
  expect(mailLocalTime("2026-10-15T04:29:39Z", "America/New_York")).toContain(
    "00:29"
  )
  expect(mailLocalTime("2026-10-15 04:29")).toContain("时区未提供")
  expect(mailLocalTime("not a date")).toContain("时间格式待核对")
  expect(mailLocalTime(undefined)).toBe("时间未提供")
})
it("shows actual deadline text, never empty placeholders", () => {
  for (const value of [
    null,
    "",
    "原文未提供明确截止时间",
    "未提供",
    "not specified",
    "尽快",
    "ASAP",
    "may be needed",
  ])
    expect(visibleDeadline(value)).toBeNull()
  expect(visibleDeadline("10月20日17点前")).toBe("10月20日17点前")
})
