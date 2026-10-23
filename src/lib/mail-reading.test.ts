import { expect, it } from "vitest"
import { mailSections, bodyLanguageMatches } from "./mail-reading"
it("folds recognizable footer lines while preserving tail payment and deadline conditions", () => {
  const source =
    "Please confirm.\n1455 Market Street\n© 2026 Example\nPrivacy Policy | Terms of Service\nDo not pay 500 USD unless approved by 2026-10-31."
  const result = mailSections(source)
  expect(result.footer).toContain("1455")
  expect(result.body).toContain("500 USD unless approved by 2026-10-31")
  expect(result.body).not.toContain("©")
  expect(source).toContain(result.footer.split("\n")[0])
  expect(
    mailSections(
      "Privacy Policy\nNew terms become effective by 2026-10-31.\nConfirm your payment."
    ).footer
  ).toBe("")
  expect(
    mailSections("Amount 500\n2026-10-31\nDo not pay unless approved.").body
  ).toContain("2026-10-31")
})
it("is conservative with ambiguous prose and does not infer a language from a URL", () => {
  expect(
    mailSections(
      "© 2026 Example\nPrivacy Policy\nThis paragraph contains substantive context."
    ).footer
  ).toBe("")
  expect(
    bodyLanguageMatches(
      "发件人：Example\n这是一段中文正文，请核对付款条件与截止时间。",
      "zh"
    )
  ).toBe(true)
  expect(bodyLanguageMatches("Please review the original notice.", "en")).toBe(
    true
  )
  expect(bodyLanguageMatches("https://example.test/path", "en")).toBe(false)
  expect(bodyLanguageMatches("日本語のテキストをご確認ください。", "zh")).toBe(
    false
  )
})
it("folds bare tracking destinations only inside a proven footer and keeps action-adjacent links", () => {
  const url = "https://track.example.test/opaque?token=123456"
  expect(
    mailSections(
      `Main context.\n© 2026 Example\nPrivacy Policy | Terms of Service\n${url}`
    ).footer
  ).toContain(url)
  expect(
    mailSections(
      `© 2026 Example\nPrivacy Policy | Terms of Service\nDo not pay until approved.\n${url}`
    ).body
  ).toContain(url)
})
it("does not reclassify a substantive policy heading as a footer across an action paragraph", () => {
  const body =
    "Privacy Policy\nNew terms become effective on 2026-10-31.\n© 2026 Example\nTerms of Service"
  const parts = mailSections(body)
  expect(parts.body).toContain("Privacy Policy")
  expect(parts.body).toContain("effective on 2026-10-31")
  expect(parts.footer).toContain("© 2026")
})
it("recognizes standalone navigation labels and keeps their raw destinations in the folded footer", () => {
  const url = "https://track.example.test/?p=" + "abc123".repeat(40)
  const body = `Substantive main paragraph.\nExample\n1455 3rd St\nSan Francisco, CA 94158\n[Privacy](<${url}>) · [Terms](<${url}>)\n© 2015–2026 Example\n${url}`
  const sections = mailSections(body)
  expect(sections.body).toBe("Substantive main paragraph.")
  expect(sections.footer).toContain(url)
  expect(sections.footer).toContain("1455 3rd St")
})
