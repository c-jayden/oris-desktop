// Convert editable pronunciation rows to the provider format and validate their limits.
import { t } from "@/lib/i18n"
import type { PronunciationRule, PronunciationScope } from "@/lib/api-types"
export interface PronunciationEntry {
  id: number
  word: string
  pronunciation: string
  scope: PronunciationScope
}

export function pronunciationEntries(
  input: string[] | { tone?: string[]; rules?: PronunciationRule[] } | undefined
): PronunciationEntry[] {
  if (!input) return []
  if (!Array.isArray(input) && input.rules?.length) {
    return input.rules.map((rule, id) => ({
      id,
      word: rule.word,
      pronunciation: rule.pronunciation,
      scope: rule.scope === "zh" || rule.scope === "en" ? rule.scope : "all",
    }))
  }
  const values = Array.isArray(input) ? input : (input.tone ?? [])
  return values.map((value, id) => {
    const separator = value.indexOf("/")
    return {
      id,
      word: separator < 0 ? value : value.slice(0, separator),
      pronunciation: separator < 0 ? "" : value.slice(separator + 1),
      scope: "all" as const,
    }
  })
}

export function pronunciationRules(
  entries: (Omit<PronunciationEntry, "scope"> & {
    scope?: PronunciationScope
  })[]
): PronunciationRule[] {
  if (entries.length > 100) throw new Error(t("发音词典最多添加 100 条。"))
  return entries.map((entry, index) => {
    const value = `${entry.word}/${entry.pronunciation}`
    if (
      !entry.word.trim() ||
      !entry.pronunciation.trim() ||
      entry.word.includes("/") ||
      /\p{Cc}/u.test(value) ||
      new TextEncoder().encode(value).length > 512
    )
      throw new Error(
        t("第 {0} 条请填写词语和发音；词语不能含 /，每条最多 512 字节。", [
          index + 1,
        ])
      )
    return {
      word: entry.word,
      pronunciation: entry.pronunciation,
      scope: entry.scope === "zh" || entry.scope === "en" ? entry.scope : "all",
    }
  })
}

export function pronunciationValues(
  entries: (Omit<PronunciationEntry, "scope"> & {
    scope?: PronunciationScope
  })[]
): string[] {
  return pronunciationRules(entries).map(
    (rule) => `${rule.word}/${rule.pronunciation}`
  )
}
