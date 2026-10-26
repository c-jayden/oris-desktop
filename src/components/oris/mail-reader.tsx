// Keep original mail and translated presentation separate while exposing their reading states.
import { useMemo, useState, type ReactNode } from "react"
import { CircleAlert, LoaderCircle } from "lucide-react"
import type { EventRecord, Job, MailPresentation } from "@/lib/api"
import { mailSections, bodyLanguageMatches } from "@/lib/mail-reading"
import { mailLocalTime } from "@/lib/mail-presentation"
import { systemText, t } from "@/lib/i18n"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"
import { ExpandableBody } from "./expandable-body"
import { MessageText } from "./message-text"
import { BusyButton } from "./form-controls"

function TranslationTab({ job }: { job: Job }) {
  const [hintOpen, setHintOpen] = useState(false)
  const content = job.content
  const idle =
    !content ||
    ["completed", "not_needed", ""].includes(content.translation_state)
  if (idle) return <TabsTrigger value="translation">{t("译文")}</TabsTrigger>
  const done = content.translation_done,
    total = content.translation_total
  const working = ["pending", "running", "retry"].includes(
    content.translation_state
  )
  const label = working
    ? total <= 1
      ? t("正在翻译正文")
      : t("已完成 {0}/{1} 段；表示完成段落比例，不是剩余时间。", [done, total])
    : t("全文翻译尚未完成")
  return (
    <TooltipProvider>
      <Tooltip open={hintOpen} onOpenChange={setHintOpen}>
        <TabsTrigger
          value="translation"
          aria-description={label}
          onFocus={() => setHintOpen(true)}
          onBlur={() => setHintOpen(false)}
          onPointerEnter={() => setHintOpen(true)}
          onPointerLeave={() => setHintOpen(false)}
        >
          {t("译文")}
          <TooltipTrigger asChild>
            <span className="translation-indicator" aria-hidden="true">
              {working && total <= 1 ? (
                <LoaderCircle className="animate-spin" />
              ) : working ? (
                <svg viewBox="0 0 20 20">
                  <circle cx="10" cy="10" r="7" className="progress-track" />
                  <circle
                    cx="10"
                    cy="10"
                    r="7"
                    pathLength="1"
                    strokeDasharray={`${Math.max(0, Math.min(1, done / Math.max(1, total)))} 1`}
                    transform="rotate(-90 10 10)"
                  />
                </svg>
              ) : (
                <CircleAlert />
              )}
            </span>
          </TooltipTrigger>
        </TabsTrigger>
        <TooltipContent>{label}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  )
}
function DocumentBody({
  text,
  brand,
  label,
  visible,
}: {
  text: string
  brand: string
  label: string
  visible: boolean
}) {
  const sections = useMemo(() => mailSections(text, brand), [text, brand])
  const [complete, setComplete] = useState(false)
  return (
    <>
      <ExpandableBody
        text={complete ? text : sections.body}
        label={complete ? t("完整内容 · 收到的文本") : label}
        visible={visible}
        hideLabel={!complete && (label === t("译文") || label === t("原文"))}
      />
      {sections.footer && !complete && (
        <details className="mail-footer">
          <summary>
            <span className="footer-closed">{t("邮件页脚 · 展开")}</span>
            <span className="footer-open">{t("邮件页脚 · 收起")}</span>
          </summary>
          <div className="reading-footer-copy">
            <MessageText text={sections.footer} compactLinks />
          </div>
        </details>
      )}
      {sections.footer && (
        <button
          type="button"
          className="reading-link reading-full-source"
          aria-pressed={complete}
          onClick={() => setComplete((value) => !value)}
        >
          {t(complete ? "返回正文视图" : "查看完整内容（含页脚）")}
        </button>
      )}
    </>
  )
}
export function MailReader({
  job,
  event,
  originalText,
  title,
  sender,
  date,
  presentation,
  language,
  multiple,
  actions,
  missing,
  readError,
  readNote,
  retryTranslation,
  retrying,
  tabValue,
  onTabChange,
}: {
  job: Job
  event: EventRecord
  originalText: string
  title: string
  sender: string
  date?: string | null
  presentation?: MailPresentation
  language: string
  multiple: boolean
  actions: ReactNode
  missing: boolean
  readError?: string
  readNote?: string
  retryTranslation: () => void
  retrying: boolean
  tabValue?: string
  onTabChange?: (value: string) => void
}) {
  const translate =
    event.source_kind === "mail" &&
    Boolean(presentation || job.content?.translation_state) &&
    !bodyLanguageMatches(originalText, language)
  const [localTab, setLocalTab] = useState("translation")
  const tab = tabValue ?? localTab
  const setTab = onTabChange ?? setLocalTab
  const change = (value: string) => setTab(value)
  const body = originalText.replace(/^发件人：[^\n]*\n/, "")
  return (
    <section
      className="mail-reader"
      aria-label={
        multiple
          ? title
          : t(event.source_kind === "mail" ? "邮件正文" : "消息正文")
      }
    >
      {multiple && (
        <h3 className="reading-source-title">{presentation?.title || title}</h3>
      )}
      <p className="form-hint">
        {event.source}
        {date && ` · ${mailLocalTime(date)}`}
      </p>
      {translate ? (
        <Tabs value={tab} onValueChange={change}>
          <div className="reading-tabs">
            <TabsList variant="line" aria-label={t("正文语言")}>
              <TranslationTab job={job} />
              <TabsTrigger value="original">{t("原文")}</TabsTrigger>
            </TabsList>
          </div>
          <TabsContent
            value="translation"
            forceMount
            hidden={tab !== "translation"}
          >
            {presentation?.sender && (
              <p className="form-hint reading-sender">{presentation.sender}</p>
            )}
            {["failed", "partial"].includes(
              job.content?.translation_state || ""
            ) && (
              <div className="translation-problem">
                <p>
                  {systemText(
                    job.content?.translation_error ||
                      t("部分正文未完成翻译，请核对原文。")
                  )}
                </p>
                {job.content?.translation_state === "failed" && (
                  <BusyButton
                    variant="ghost"
                    size="sm"
                    busy={retrying}
                    onClick={retryTranslation}
                  >
                    {t("重试翻译")}
                  </BusyButton>
                )}
              </div>
            )}
            {presentation?.body.trim() ? (
              <DocumentBody
                text={presentation.body}
                brand={presentation.sender}
                label={t("译文")}
                visible={tab === "translation"}
              />
            ) : (
              <p className="form-hint">
                {t("译文尚未就绪，可立即切换到原文查看。")}
              </p>
            )}
          </TabsContent>
          <TabsContent value="original" forceMount hidden={tab !== "original"}>
            <p className="form-hint reading-sender">
              {title}
              {sender && ` · ${sender}`}
            </p>
            <DocumentBody
              text={body}
              brand={sender}
              label={t("原文")}
              visible={tab === "original"}
            />
          </TabsContent>
        </Tabs>
      ) : (
        <DocumentBody text={body} brand={sender} label={t("正文")} visible />
      )}
      {missing && (
        <div className="reading-recovery">
          <p className="form-hint">
            {t("正文缺失或读取异常，可重新读取源邮件。")}
          </p>
          {actions}
        </div>
      )}
      {readError && (
        <p role="alert" className="form-hint text-destructive">
          {t("原文操作未完成：")}
          {systemText(readError)}
        </p>
      )}
      {readNote && (
        <p role="status" className="form-hint">
          {readNote}
        </p>
      )}
    </section>
  )
}
