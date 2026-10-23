// Only application-owned text is translated. Never pass user message bodies here.
import english from "@/locales/en.json"
export type Language = "zh" | "en"
let language: Language = "zh"
const listeners = new Set<() => void>()
export const getLanguage = () => language
export const appLocale = () => (language === "en" ? "en-US" : "zh-CN")
export const subscribeLanguage = (listener: () => void) => {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}
export function setLanguage(next: Language) {
  if (typeof document !== "undefined")
    document.documentElement.lang = next === "en" ? "en" : "zh-CN"
  if (language === next) return
  language = next
  listeners.forEach((listener) => listener())
}
const catalog: Record<string, string> = english
export function t(key: string, values: readonly unknown[] = []): string {
  const template = language === "en" ? (catalog[key] ?? key) : key
  const pluralized = template.replace(
    /\{(\d+)\|([^|{}]+)\|([^{}]+)\}/g,
    (_, index: string, one: string, other: string) =>
      new Intl.PluralRules(appLocale()).select(
        Number(values[Number(index)])
      ) === "one"
        ? one
        : other
  )
  return pluralized.replace(/\{(\d+)\}/g, (match, index: string) =>
    Number(index) < values.length ? String(values[Number(index)] ?? "") : match
  )
}
// Exact and anchored template matches only, at explicit status/error boundaries.
// Values captured from templates (paths, source names, provider details) stay untouched.
function pattern(key: string) {
  const parts = key.split(/(\{\d+\}|\{\d+\|[^{}]+\})/g)
  const indexes: number[] = []
  return {
    indexes,
    regex: new RegExp(
      "^" +
        parts
          .map((part) => {
            if (/^\{\d+\}$/.test(part)) {
              indexes.push(Number(part.slice(1, -1)))
              return "([\\s\\S]*?)"
            }
            const plural = /^\{\d+\|([^|{}]+)\|([^{}]+)\}$/.exec(part)
            if (plural)
              return (
                "(?:" +
                plural
                  .slice(1)
                  .map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"))
                  .join("|") +
                ")"
              )
            return part.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")
          })
          .join("") +
        "$"
    ),
  }
}
const templates = Object.entries(catalog)
  .filter(
    ([key]) =>
      /\{\d+\}/.test(key) && key.replace(/\{\d+\}/g, "").trim().length > 0
  )
  .map(([key, en]) => ({
    key,
    en,
    zhPattern: pattern(key),
    enPattern: pattern(en),
  }))
const reverse = new Map(Object.entries(catalog).map(([zh, en]) => [en, zh]))
const nestedSystemArguments: Record<string, number[]> = {
  "{0}：{1} 条成功，{2} 条失败。{3}": [0, 3],
  "连接失败：{0}；{1} 秒后重试": [0],
  "检查失败：{0}": [0],
  "操作未完成，当前连接未切换。{0}": [0],
  "无法读取本机状态：{0}": [0],
  "无法退出 ORIS，请重试：{0}": [0],
  "状态监听未连接：{0}": [0],
  "偏好未保存，已恢复原值：{0}": [0],
  "AI整理失败，未播报原文，等待重新整理：{0}": [0],
  "IMAP {0}：{1}，请重试；重复出现时请反馈此阶段信息": [0, 1],
  "{0}；仅标题和发件人的分析也失败：{1}": [0, 1],
  "{0}；已停止后续AI调用，请修复后重试": [0],
  "回顾汇总保存失败：{0}": [0],
  "标题读取失败：{0}": [0],
  "旧正文编码不可读，重新读取失败：{0}": [0],
  "草稿已保存，未生效；原连接保持不变。{0}": [0],
  "连接验证成功，但草稿未生效：{0}": [0],
  "音色加载失败：{0}。当前选择已保留。": [0],
  "无法读取系统授权状态：{0}": [0],
  "{0}，至少需要 3 帧。{1}。": [0, 1],
  "{0}。身份样本已保存，当前共 {1} 组角度；未保存照片。": [0],
  "{0}，身份核验通过。": [0],
  "在场状态：{0}。{1}。打开在场检测设置": [0, 1],
}
export function systemText(
  value: string | null | undefined,
  depth = 0
): string {
  if (!value) return ""
  if (catalog[value]) return t(value)
  if (language === "zh" && reverse.has(value)) return reverse.get(value)!
  for (const entry of templates) {
    const candidates =
      language === "en"
        ? [entry.zhPattern, entry.enPattern]
        : [entry.enPattern, entry.zhPattern]
    const candidate = candidates.find((item) => item.regex.test(value))
    if (!candidate) continue
    const match = candidate.regex.exec(value)!
    const args: string[] = []
    candidate.indexes.forEach((index, slot) => {
      args[index] = match[slot + 1]
    })
    if (depth < 4)
      for (const index of nestedSystemArguments[entry.key] ?? [])
        args[index] = systemText(args[index], depth + 1)
    return t(entry.key, args)
  }
  return value
}
