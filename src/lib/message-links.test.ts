import { expect, it } from "vitest"
import { messageLinks } from "./message-links"
it("preserves real destinations with parentheses in standard and angle Markdown", () => {
  const parts = messageLinks(
    "[平台](https://example.test/a(b)?x=1) [原文](<https://example.test/a(b)?x=1>)"
  )
  expect(parts.filter((p) => p.url).map((p) => p.url)).toEqual([
    "https://example.test/a(b)?x=1",
    "https://example.test/a(b)?x=1",
  ])
  expect(parts.filter((p) => p.url).map((p) => p.text)).toEqual([
    "平台",
    "原文",
  ])
})
it("never makes unsafe source markup executable", () => {
  expect(
    messageLinks("<script>bad()</script> [bad](javascript:alert(1))").some(
      (p) => p.url
    )
  ).toBe(false)
  expect(
    messageLinks("[bad](https://user:password@example.test)").some((p) => p.url)
  ).toBe(false)
})
it("supports encoded angle enclosures, escapes, bare addresses and complete opaque queries", () => {
  const url =
    "https://track.example.test/a(b)?p=" +
    "abc_123-xyz=".repeat(40) +
    "&x=one%2Ftwo"
  const source = `[Privacy](&lt;${url}&gt;) · [Terms](<${url}>)\n${url}\nhelp@example.test\n[paren](https://example.test/a\\(b\\)?x=1)`
  const links = messageLinks(source).filter((p) => p.url)
  expect(links.slice(0, 3).map((p) => p.url)).toEqual([url, url, url])
  expect(links[0].text).toBe("Privacy")
  expect(links[3].url).toBe("mailto:help@example.test")
  expect(links[4].url).toBe("https://example.test/a(b)?x=1")
  expect(
    messageLinks("[x](<https://example.test/?a=1&amp;amp;b=2>)").find(
      (p) => p.url
    )?.url
  ).toBe("https://example.test/?a=1&amp;b=2")
})
