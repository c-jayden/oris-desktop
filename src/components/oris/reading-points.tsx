// Display derived points alongside the exact original evidence available for inspection.
import { useState } from "react"
import type { EventRecord, Job } from "@/lib/api"
import { t, systemText } from "@/lib/i18n"
import { MessageText } from "./message-text"
import { BusyButton } from "./form-controls"

export function ReadingPoints({
  job,
  events,
  onEvidence,
  onPrepare,
  language,
  busy,
}: {
  job: Job
  events: EventRecord[]
  onEvidence: (eventId: string) => void
  onPrepare: (retry: boolean) => void
  language: string
  busy: boolean
}) {
  const [open, setOpen] = useState(false)
  const [copyError, setCopyError] = useState<string | null>(null)
  const reading = job.content?.reading
  const ready =
    reading?.version === "reading-v1" &&
    reading.language === language &&
    reading.state === "ready"
  if (!job.content?.facts.length) return null
  const evidence = (indices: number[]) =>
    indices.filter(
      (index, position) =>
        !indices.slice(0, position).some((previous) => {
          const a = job.content?.facts[index],
            b = job.content?.facts[previous]
          return (
            a &&
            b &&
            a.event_id === b.event_id &&
            a.start === b.start &&
            a.end === b.end &&
            a.quote === b.quote
          )
        })
    )
  const copy = (text: string) => {
    void Promise.resolve()
      .then(() => navigator.clipboard.writeText(text))
      .catch(() => setCopyError(text))
  }
  return (
    <section className="reading-points">
      <button
        type="button"
        className="reading-link"
        aria-expanded={open}
        onClick={() => {
          setOpen((value) => !value)
          if (!open) onPrepare(false)
        }}
      >
        {t(open ? "收起要点" : "查看要点")}
      </button>
      {open &&
        (!ready ? (
          <div className="reading-point-status">
            <p role="status">
              {t(
                reading?.state === "failed"
                  ? "要点整理未完成，原始依据保留。"
                  : reading?.state === "pending" || busy
                    ? "正在归纳要点，可继续播放简报。"
                    : "要点尚未生成，可重试要点。"
              )}
            </p>
            {reading?.error && <p>{systemText(reading.error)}</p>}
            {reading?.state !== "pending" && !busy && (
              <BusyButton
                variant="ghost"
                size="sm"
                busy={busy}
                onClick={() => onPrepare(true)}
              >
                {t("重试要点")}
              </BusyButton>
            )}
          </div>
        ) : reading.points.length ? (
          <ol className="reading-point-list">
            {reading.points.map((point, index) => (
              <li key={index}>
                <h3>{point.topic}</h3>
                <p>
                  <MessageText text={point.summary} compactLinks />
                </p>
                <details className="reading-evidence">
                  <summary>{t("查看依据")}</summary>
                  {evidence(point.evidence).map((index) => {
                    const fact = job.content?.facts[index]
                    if (!fact) return null
                    return (
                      <div className="reading-evidence-item" key={index}>
                        {events.length > 1 && (
                          <p className="form-hint">
                            {
                              events.find((event) => event.id === fact.event_id)
                                ?.title
                            }
                          </p>
                        )}
                        <blockquote>
                          <MessageText text={fact.quote} compactLinks />
                        </blockquote>
                        <div className="reading-evidence-actions">
                          <button
                            type="button"
                            className="reading-link"
                            onClick={() => onEvidence(fact.event_id)}
                          >
                            {t("查看本次整理依据")}
                          </button>
                          <button
                            type="button"
                            className="reading-link"
                            onClick={() => copy(fact.quote)}
                          >
                            {t("复制依据")}
                          </button>
                        </div>
                      </div>
                    )
                  })}
                </details>
              </li>
            ))}
          </ol>
        ) : (
          <p className="form-hint">
            {t("没有额外正文要点，完整内容仍可在原文中查看。")}
          </p>
        ))}
      {copyError !== null && (
        <label className="reading-copy-fallback">
          {t("请选中原始依据复制")}
          <textarea readOnly value={copyError} rows={4} />
        </label>
      )}
    </section>
  )
}
