// Parse visible text and link destinations for safe message rendering without executing HTML.
import { Lexer, type Token } from "marked"
export interface MessagePart {
  text: string
  url?: string
}
function safe(url: string) {
  try {
    const parsed = new URL(url)
    return (
      ["http:", "https:", "mailto:"].includes(parsed.protocol) &&
      !parsed.username &&
      !parsed.password
    )
  } catch {
    return false
  }
}
// Decode textual entity enclosures, never percent-encoded URL parameters.
function destinationEntities(text: string) {
  return text.replace(
    /&(?:lt|gt|amp|quot|apos|#\d+|#x[\da-f]+);/gi,
    (value) => {
      const key = value.slice(1, -1).toLowerCase()
      const named: Record<string, string> = {
        lt: "<",
        gt: ">",
        amp: "&",
        quot: '"',
        apos: "'",
      }
      if (named[key]) return named[key]
      const n = key.startsWith("#x")
        ? parseInt(key.slice(2), 16)
        : parseInt(key.slice(1), 10)
      return n > 0 && n <= 0x10ffff && !(n >= 0xd800 && n <= 0xdfff)
        ? String.fromCodePoint(n)
        : value
    }
  )
}
// CommonMark/GFM tokenization handles escapes, balanced destinations and email
// autolinks. Tokens are rendered as inert text/allowlisted anchors, never HTML.
export function messageLinks(source: string): MessagePart[] {
  const parts: MessagePart[] = []
  const push = (text: string, url?: string) => {
    if (!text) return
    if (!url && parts.length && !parts.at(-1)!.url)
      parts[parts.length - 1].text += text
    else parts.push({ text, ...(url ? { url } : {}) })
  }
  const label = (tokens: Token[]): string =>
    tokens
      .map((token) =>
        "tokens" in token && token.tokens
          ? label(token.tokens)
          : "text" in token
            ? String(token.text)
            : token.raw
      )
      .join("")
  const visit = (tokens: Token[]) => {
    for (const token of tokens) {
      if (token.type === "link" && "href" in token) {
        let url = destinationEntities(String(token.href)).replace(
          /[\r\n\t]/g,
          ""
        )
        if (url.startsWith("<") && url.endsWith(">")) url = url.slice(1, -1)
        if (safe(url)) {
          push(
            destinationEntities(
              "tokens" in token && token.tokens
                ? label(token.tokens)
                : String(token.text)
            ),
            url
          )
        } else push(token.raw)
      } else if (
        ["em", "strong", "del"].includes(token.type) &&
        "tokens" in token &&
        token.tokens
      )
        visit(token.tokens)
      else if (token.type === "escape" || token.type === "codespan")
        push("text" in token ? String(token.text) : token.raw)
      else if (token.type === "image")
        push("text" in token ? String(token.text) : "")
      else push(token.raw)
    }
  }
  visit(Lexer.lexInline(source, { gfm: true, breaks: false }))
  return parts
}
