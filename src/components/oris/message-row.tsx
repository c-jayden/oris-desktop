import { t } from "@/lib/i18n"
import { summaryFeedback } from "@/lib/summary-state"
import { useLanguage } from "@/lib/use-language"
// Show queued messages, their original text, and actions for one selected job.
import { Badge } from "@/components/ui/badge"
import { Checkbox } from "@/components/ui/checkbox"
import { type Job } from "@/lib/api"
import {
  jobTitle,
  reasonLabel,
  relativeTime,
  statusLabel,
} from "@/lib/presentation"
import { cn } from "@/lib/utils"
import { useWorkspace } from "@/lib/workspace"
import { CheckCheck, Clock3 } from "lucide-react"

import { SourceIcon } from "@/components/oris/source-icon"

function searchSnippet(
  job: Job,
  events: { id: string; title: string; body: string }[],
  query: string
) {
  const term = query.trim().toLowerCase()
  const member = events.find(
    (event) =>
      job.event_ids.includes(event.id) &&
      `${event.title} ${event.body}`.toLowerCase().includes(term)
  )
  const text = member
    ? `${member.title} ${member.body}`
    : `${job.title} ${job.text} ${job.original_text} ${job.source_name}`
  const index = text.toLowerCase().indexOf(term)
  return `${member ? t("原始消息命中") : t("记录命中")}：${index > 30 ? "…" : ""}${text.slice(Math.max(0, index - 30), Math.max(0, index) + term.length + 60)}`
}

export function MessageRow({
  job,
  history,
  query,
  current,
  selecting,
  selected,
  busy,
  onInspect,
  onSelect,
}: {
  job: Job
  history: boolean
  query: string
  current: boolean
  selecting: boolean
  selected: boolean
  busy: boolean
  onInspect: (origin: HTMLButtonElement) => void
  onSelect: (selected: boolean) => void
}) {
  useLanguage()
  const { snapshot } = useWorkspace()
  return (
    <div
      className="message-row-wrapper"
      data-current={current}
      data-selected={selecting && selected}
    >
      <button
        className={cn("message-row", history && "message-row-history")}
        aria-current={current ? "true" : undefined}
        onClick={(event) => {
          onInspect(event.currentTarget)
        }}
      >
        <span className="message-row-meta">
          <SourceIcon sourceId={job.source_id} />
          <span>{job.source_name}</span>
          {history && (
            <Badge
              variant={job.status === "failed" ? "destructive" : "outline"}
            >
              {summaryFeedback(job)?.label || statusLabel(job.status)}
            </Badge>
          )}
          <time dateTime={new Date(job.created_at).toISOString()}>
            {relativeTime(job.created_at)}
          </time>
        </span>
        <span className="message-row-title">
          {jobTitle(
            (job.presentation_count ?? job.mail_presentations?.length) === 1 &&
              job.output_language === snapshot.settings.output_language
              ? job.mail_presentations?.[0]?.title || job.title
              : job.title,
            job.kind
          )}
        </span>
        {(job.member_count ?? job.event_ids.length) > 1 && (
          <span className="text-xs text-muted-foreground">
            {t("已合并 · {0} 条原始消息", [
              job.member_count ?? job.event_ids.length,
            ])}
          </span>
        )}
        {query.trim() && (
          <span className="message-row-preview">
            {job.search_excerpt
              ? `${t("记录命中")}：${job.search_excerpt}`
              : searchSnippet(job, snapshot.events, query)}
          </span>
        )}
        {history && job.handled && (
          <span className="connection-state">
            <CheckCheck />
            {t("已处理")}
          </span>
        )}
        {!history && (
          <>
            <span className="message-row-preview">
              {job.text || job.original_text}
            </span>
            <span className="flex items-center gap-2">
              <Badge
                variant={job.status === "failed" ? "destructive" : "outline"}
              >
                {summaryFeedback(job)?.label || statusLabel(job.status)}
              </Badge>
              {job.handled ? (
                <span className="connection-state">
                  <CheckCheck />
                  {t("已处理")}
                </span>
              ) : (
                job.wait_reason && (
                  <span className="connection-state">
                    <Clock3 />
                    {summaryFeedback(job)?.waitingLabel ||
                      reasonLabel(job.wait_reason)}
                  </span>
                )
              )}
            </span>
          </>
        )}
      </button>
      {selecting && (
        <label className="message-row-select" htmlFor={`select-${job.id}`}>
          <Checkbox
            id={`select-${job.id}`}
            aria-label={t("选择记录：{0}", [
              jobTitle(
                (job.presentation_count ?? job.mail_presentations?.length) ===
                  1 && job.output_language === snapshot.settings.output_language
                  ? job.mail_presentations?.[0]?.title || job.title
                  : job.title,
                job.kind
              ),
            ])}
            checked={selected}
            disabled={busy}
            onCheckedChange={(value) => onSelect(value === true)}
          />
        </label>
      )}
    </div>
  )
}
