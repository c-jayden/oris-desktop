import { describe, expect, it } from "vitest"
import { appSearchTerms, appMatchRank, normalizeAppQuery } from "./app-search"
const wechat = {
  bundle_id: "com.tencent.xinWeChat",
  name: "微信",
  aliases: ["WeChat"],
}
describe("application search", () => {
  it.each([
    "微信",
    "WeChat",
    "WECHAT",
    "weixin",
    "wei xin",
    "wx",
    "ｗｘ",
    "wēixìn",
  ])("finds WeChat with %s", (query) => {
    expect(appMatchRank(appSearchTerms(wechat), normalizeAppQuery(query))).toBe(
      0
    )
  })
  it("supports long initials and partial pinyin", () => {
    const terms = appSearchTerms({
      bundle_id: "devtools",
      name: "微信开发者工具",
      aliases: ["Wechat Devtools"],
    })
    expect(appMatchRank(terms, normalizeAppQuery("wxkf"))).toBe(1)
    expect(appMatchRank(terms, normalizeAppQuery("kaifazhe"))).toBe(2)
    expect(appMatchRank(terms, normalizeAppQuery("Wechat Devtools"))).toBe(0)
  })
  it("uses phrase pronunciation and preserves mixed Latin letters", () => {
    const terms = appSearchTerms({ bundle_id: "qqmusic", name: "QQ音乐" })
    expect(terms).toContain("qqyinyue")
    expect(terms).toContain("qqyy")
  })
  it("puts exact matches ahead of longer app names", () => {
    const exact = appMatchRank(appSearchTerms(wechat), "wx")
    const longer = appMatchRank(
      appSearchTerms({ bundle_id: "devtools", name: "微信开发者工具" }),
      "wx"
    )
    expect(exact).toBeLessThan(longer)
    expect(appMatchRank(appSearchTerms(wechat), "不存在")).toBe(Infinity)
  })
})
