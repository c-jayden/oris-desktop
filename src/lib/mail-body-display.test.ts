import { expect, it } from "vitest"
import { mailBodyDisplay } from "./mail-body-display"
it("removes edge blank lines and collapses whitespace-only gaps while preserving indentation", () => {
  const original =
    "\r\n \t\r\nFirst paragraph\r\n\r\n  \r\n\r\n  code()\r\n\tcolumn\tvalue\r\n\r\nLast paragraph\r\n\r\n \t"
  expect(mailBodyDisplay(original)).toBe(
    "First paragraph\n\n  code()\n\tcolumn\tvalue\n\nLast paragraph"
  )
  expect(original.startsWith("\r\n \t")).toBe(true)
})
it("handles empty content and keeps truncation notices and paragraph content", () => {
  expect(mailBodyDisplay("\r\n\t \n\u00a0")).toBe("")
  expect(mailBodyDisplay("\n正文\n\n\n[Content truncated]\n ")).toBe(
    "正文\n\n[Content truncated]"
  )
  expect(mailBodyDisplay("  indented\nnext line  ")).toBe(
    "  indented\nnext line  "
  )
})
