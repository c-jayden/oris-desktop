// Split readable mail content from recognizable footers while retaining substantive notices.
import { messageLinks } from "./message-links"

export function protectedStatement(text: string) {
  return /(?:\b(?:pay|payment|invoice|refund|credit|deadline|due|expires?|unless|must|not|never|approved?|confirm|effective|changed?)\b|付款|支付|金额|退款|积分|截止|期限|到期|除非|不得|不要|尚未|必须|确认|生效|变更)/i.test(
    text
  )
}
function footerKind(line: string) {
  if (protectedStatement(line)) return ""
  if (/©|\bcopyright\b|all rights reserved|版权所有/i.test(line))
    return "copyright"
  const links = messageLinks(line)
  const nav = links.filter((part) => part.url).map((part) => part.text.trim())
  const onlyNavigation = links.every(
    (part) => Boolean(part.url) || /^[\s·|,;.]*$/.test(part.text)
  )
  if (
    /privacy policy|隐私政策|隐私权政策/i.test(line) ||
    (onlyNavigation &&
      nav.some((label) =>
        /^(?:Privacy|Privacy Policy|隐私|隐私政策)$/i.test(label)
      ))
  )
    return "privacy"
  if (
    /terms of (?:service|use)|服务条款|使用条款/i.test(line) ||
    (onlyNavigation &&
      nav.some((label) =>
        /^(?:Terms|Terms of Service|条款|服务条款)$/i.test(label)
      ))
  )
    return "terms"
  if (/unsubscribe|取消订阅|退订/i.test(line)) return "unsubscribe"
  if (
    /\bapp store\b|\bgoogle play\b|apps\.apple\.com|play\.google\.com/i.test(
      line
    )
  )
    return "store"
  return ""
}
// Fold only a recognizable footer region with two independent strong signals.
// Unclassified prose and action/amount/condition statements stay in the body.
export function mailSections(text: string, brand = "") {
  const lines = text.split("\n")
  const copyright = lines
    .filter((line) => /©|copyright|版权所有/i.test(line))
    .map((line) =>
      line
        .toLowerCase()
        .replace(/all rights reserved[ .]*$/i, "")
        .trim()
    )
  const brandName = brand
    .replace(/<[^>]*>/g, "")
    .trim()
    .toLowerCase()
  const protectedLinks = new Set(
    lines.filter(
      (line, index) =>
        /^https?:\/\/\S+$/i.test(line.trim()) &&
        [lines[index - 1], lines[index + 1]].some(
          (value) => value && protectedStatement(value)
        )
    )
  )
  const known = (line: string) =>
    !line.trim() ||
    Boolean(footerKind(line)) ||
    (!protectedStatement(line) &&
      ((brandName.length > 2 && line.trim().toLowerCase() === brandName) ||
        (line.trim().length > 2 &&
          line.trim().length < 80 &&
          !/[\d/=?]/.test(line) &&
          copyright.some((holder) =>
            holder.endsWith(line.trim().toLowerCase())
          )) ||
        /\b\d{1,6}\s+.{1,60}\b(?:street|st\.?|avenue|ave\.?|road|rd\.?|suite|floor)\b/i.test(
          line
        ) ||
        (/\d/.test(line) &&
          /\b(?:San Francisco|California|New York|London)\b.{0,30}\b[A-Z0-9 -]{3,12}$/i.test(
            line
          )) ||
        /^(?:United States|United Kingdom|USA|美国|英国|Canada|加拿大)[ .]*$/i.test(
          line.trim()
        ) ||
        (/^https?:\/\/\S+$/i.test(line.trim()) && !protectedLinks.has(line))))
  let start = lines.length
  const kinds = new Set<string>()
  for (let index = lines.length - 1; index >= 0; index--) {
    const line = lines[index]
    if (protectedStatement(line) && kinds.size > 0) break
    if (!known(line) && !protectedStatement(line)) break
    const kind = footerKind(line)
    if (kind) {
      kinds.add(kind)
      if (/privacy policy|隐私政策|\[Privacy\]/i.test(line))
        kinds.add("privacy")
      if (/terms of (?:service|use)|服务条款|\[Terms\]/i.test(line))
        kinds.add("terms")
      if (/©|copyright|版权所有/i.test(line)) kinds.add("copyright")
    }
    start = index
  }
  if (kinds.size < 2)
    return { body: text, footer: "", footerLines: new Set<string>() }
  const footerLines = new Set(
    lines
      .slice(start)
      .filter((line) => known(line) && line.trim())
      .map((line) => line.trim())
  )
  return {
    body: lines
      .filter((line, index) => index < start || !known(line))
      .join("\n")
      .trim(),
    footer: lines.slice(start).filter(known).join("\n").trim(),
    footerLines,
  }
}
export function footerEvidence(quote: string, source: string, brand = "") {
  const footer = mailSections(source, brand).footerLines
  const lines = quote
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean)
  return lines.length > 0 && lines.every((line) => footer.has(line))
}
export function bodyLanguageMatches(text: string, language: string) {
  const prose = messageLinks(text.replace(/^发件人：[^\n]*\n/, ""))
    .filter((p) => !p.url)
    .map((p) => p.text)
    .join("")
  const han = (prose.match(/[\u3400-\u9fff]/g) ?? []).length
  const latin = (prose.match(/[A-Za-z]/g) ?? []).length
  if (/[\u3040-\u30ff\uac00-\ud7af]/.test(prose)) return false
  if (language === "zh") return han > 5 && latin < han * 0.6
  const english = new Set(
    prose
      .toLowerCase()
      .match(
        /\b(?:the|and|your|please|review|this|with|from|unless|not|will|have|you|confirm|deadline)\b/g
      ) ?? []
  )
  return (
    language === "en" &&
    han === 0 &&
    latin > 10 &&
    english.size >= 3 &&
    !/[À-ž]/.test(prose)
  )
}
