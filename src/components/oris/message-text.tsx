import { messageLinks } from "@/lib/message-links"
import { memo, useMemo, useState } from "react"
import { api } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { t } from "@/lib/i18n"
import { Link2 } from "lucide-react"

// Original anchor names and image alt text are authoritative; opaque destinations
// use their actual host. Redirect parameters are never decoded or visited.
export const MessageText = memo(function MessageText({
  text,
  compactLinks = false,
}: {
  text: string
  compactLinks?: boolean
}) {
  const [error, setError] = useState("")
  const [copied, setCopied] = useState("")
  const tokens = useMemo(() => messageLinks(text), [text])
  const parts = tokens.map((part, index) => {
    if (!part.url) return part.text
    const url = part.url
    const opaque = compactLinks && part.text === url && url.length > 80
    const label = opaque ? new URL(url).hostname || url : part.text
    return (
      <span key={index} className="reading-inline-link">
        <a
          href={url}
          title={url}
          target="_blank"
          rel="noopener noreferrer"
          className="break-all text-primary underline underline-offset-2"
          onClick={(event) => {
            event.preventDefault()
            setError("")
            void api
              .openExternalLink(url)
              .catch((reason) => setError(errorText(reason)))
          }}
        >
          {label}
        </a>
        {compactLinks && url.length > 80 && (
          <details className="link-destination">
            <summary aria-label={t("查看链接地址：{0}", [label])}>
              <Link2 aria-hidden="true" />
            </summary>
            <div>
              <textarea
                aria-label={t("真实链接地址")}
                readOnly
                value={url}
                rows={2}
              />
              <button
                type="button"
                className="reading-link"
                onClick={() => {
                  void Promise.resolve()
                    .then(() => navigator.clipboard.writeText(url))
                    .then(() => setCopied(url))
                    .catch(() =>
                      setError(t("无法自动复制，请选中链接地址复制。"))
                    )
                }}
              >
                {t(copied === url ? "已复制" : "复制链接")}
              </button>
            </div>
          </details>
        )}
      </span>
    )
  })
  return (
    <>
      {parts}
      {error && (
        <span role="alert" className="block text-destructive">
          {t("链接操作未完成：")}
          {error}
        </span>
      )}
    </>
  )
})
