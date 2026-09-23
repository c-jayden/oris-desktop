// Build once per app list, rather than converting Chinese on every key press.
import { pinyin } from "pinyin-pro"
import type { NotificationApp } from "./api"
export function normalizeAppQuery(value: string): string {
  return value
    .normalize("NFKD")
    .replace(/\p{M}/gu, "")
    .toLowerCase()
    .replace(/[\s\p{P}\p{S}]/gu, "")
}
export function appSearchTerms(app: NotificationApp): string[] {
  const terms = new Set<string>([normalizeAppQuery(app.bundle_id)])
  for (const name of new Set([app.name, ...(app.aliases ?? [])])) {
    terms.add(normalizeAppQuery(name))
    if (/\p{Script=Han}/u.test(name)) {
      terms.add(
        normalizeAppQuery(
          pinyin(name, { toneType: "none", type: "array" }).join("")
        )
      )
      terms.add(
        normalizeAppQuery(
          pinyin(name, {
            pattern: "first",
            toneType: "none",
            type: "array",
          }).join("")
        )
      )
    }
  }
  return [...terms].filter(Boolean)
}
export function appMatchRank(terms: string[], query: string): number {
  if (!query || terms.includes(query)) return 0
  if (terms.some((term) => term.startsWith(query))) return 1
  return terms.some((term) => term.includes(query)) ? 2 : Infinity
}
