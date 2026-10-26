// Display collected notification originals as compact chronological entries with optional identities.
import { ChevronDown, LoaderCircle } from "lucide-react"
import type { EventRecord } from "@/lib/api"
import { t } from "@/lib/i18n"
import { fullTime } from "@/lib/presentation"
import { ExpandableBody } from "./expandable-body"

export function NotificationOriginals({
  events,
  fallbackText,
  paging,
  showIdentity = false,
}: {
  events: EventRecord[]
  fallbackText: string
  showIdentity?: boolean
  paging?: { sources: boolean; busy: boolean; loadSources: () => void }
}) {
  return (
    <div className="notification-reader">
      {events.length ? (
        <ol className="notification-originals" aria-label={t("原始消息")}>
          {events.map((event) => {
            const timestamp = new Date(event.created_at).toISOString()
            return (
              <li key={event.id} data-original-event={event.id}>
                <div className="notification-message-meta">
                  <time dateTime={timestamp}>{fullTime(timestamp)}</time>
                  {showIdentity && (
                    <span>
                      {event.source}
                      {event.title && event.title !== event.source
                        ? ` · ${event.title}`
                        : ""}
                    </span>
                  )}
                </div>
                <ExpandableBody
                  text={event.body}
                  label={t("消息正文")}
                  hideLabel
                />
              </li>
            )
          })}
        </ol>
      ) : (
        <ExpandableBody
          text={fallbackText || t("原始消息已按保留期限清理。")}
          label={t("原始消息")}
          hideLabel
        />
      )}
      {paging?.sources && (
        <button
          type="button"
          className="reading-link notification-load-more"
          aria-busy={paging.busy}
          disabled={paging.busy}
          onClick={paging.loadSources}
        >
          {t("加载更多原始消息")}
          {paging.busy ? (
            <LoaderCircle className="animate-spin" aria-hidden="true" />
          ) : (
            <ChevronDown aria-hidden="true" />
          )}
        </button>
      )}
    </div>
  )
}
