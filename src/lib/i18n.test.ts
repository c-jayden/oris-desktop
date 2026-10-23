import { afterEach, expect, it } from "vitest"
import { getLanguage, setLanguage, systemText, t } from "./i18n"
import { calendarDate, mailLocalTime } from "./mail-presentation"
import { fullTime, jobTitle, relativeTime } from "./presentation"
import english from "@/locales/en.json"
afterEach(() => setLanguage("zh"))
it("defaults to Chinese and translates explicit application copy only", () => {
  expect(getLanguage()).toBe("zh")
  expect(t("设置")).toBe("设置")
  setLanguage("en")
  expect(t("设置")).toBe("Settings")
  expect(t("删除“{0}”？", ["设置 {0}"])).toBe("Delete “设置 {0}”?")
  expect(jobTitle("设置", "event")).toBe("设置")
  expect(jobTitle("本次邮件回顾", "mail_review")).toBe("Email review")
  expect(jobTitle("重播 · 用户邮件标题")).toBe("Replay · 用户邮件标题")
})
it("uses singular and plural forms without changing stored numeric values", () => {
  setLanguage("en")
  expect(t("{0} 天", [1])).toBe("1 day")
  expect(t("{0} 天", [7])).toBe("7 days")
  expect(t("{0} 条消息等待播报", [1])).toBe("1 message waiting")
  expect(t("{0} 条消息等待播报", [2])).toBe("2 messages waiting")
})
it("localizes nested system errors but preserves paths, source names and diagnostic codes", () => {
  setLanguage("en")
  expect(
    systemText(
      "连接失败：服务器拒绝认证，请检查账号、专用授权码及 IMAP 是否已启用；30 秒后重试"
    )
  ).toBe(
    "Connection failed: Server rejected authentication. Check the account, app password, and whether IMAP is enabled; retrying in 30 seconds"
  )
  expect(systemText("缺少人脸模型文件：/tmp/设置/model.onnx")).toBe(
    "Face model file missing: /tmp/设置/model.onnx"
  )
  expect(systemText("Unknown external diagnostic 5721")).toBe(
    "Unknown external diagnostic 5721"
  )
  const saved = t("音色加载失败：{0}。当前选择已保留。", ["音色服务地址无效"])
  expect(systemText(saved)).not.toMatch(/服务地址无效/)
  setLanguage("zh")
  expect(systemText("Provider returned HTTP 401")).toBe("服务返回 HTTP 401")
})
it("formats dates using application language while retaining input values", () => {
  const date = "2026-10-17",
    time = "2026-10-17T08:00:00+08:00"
  setLanguage("en")
  expect(calendarDate(date)).toContain("Oct")
  expect(mailLocalTime(time, "Asia/Shanghai")).not.toContain("年")
  expect(fullTime(time)).not.toContain("年")
  expect(relativeTime(Date.now() - 60000)).toBe("1 minute ago")
  setLanguage("zh")
  expect(calendarDate(date)).toContain("年")
  expect(date).toBe("2026-10-17")
})
it("keeps template argument indexes in both languages", () => {
  const indexes = (s: string) =>
    [...new Set([...s.matchAll(/\{(\d+)(?:\}|\|)/g)].map((m) => m[1]))].sort()
  for (const [key, value] of Object.entries(english))
    expect(indexes(value), key).toEqual(indexes(key))
})
