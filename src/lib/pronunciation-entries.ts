// Convert editable pronunciation rows to the provider format and validate their limits.
import { t } from "@/lib/i18n"
export interface PronunciationEntry {
  id: number
  word: string
  pronunciation: string
}

export function pronunciationEntries(values: string[]): PronunciationEntry[] {
  return values.map((value, id) => {
    const separator = value.indexOf("/")
    return {
      id,
      word: separator < 0 ? value : value.slice(0, separator),
      pronunciation: separator < 0 ? "" : value.slice(separator + 1),
    }
  })
}

export function pronunciationValues(entries: PronunciationEntry[]): string[] {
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
    return value
  })
}
