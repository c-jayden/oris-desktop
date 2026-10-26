// Page through classified mail results and fetch individual original bodies on demand.
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { api, type MailReviewItem, type MailReviewRun } from "@/lib/api"
import { systemText, t } from "@/lib/i18n"
import { mailBodyDisplay } from "@/lib/mail-body-display"
import { mailLocalTime, visibleDeadline } from "@/lib/mail-presentation"
import { errorText, fullTime } from "@/lib/presentation"
import { useLanguage } from "@/lib/use-language"
import { ArrowLeft, ArrowRight, RotateCw } from "lucide-react"
import { useCallback, useEffect, useRef, useState } from "react"
import { BusyButton, ChoiceField } from "./form-controls"
import { MessageText } from "./message-text"

const categories: Record<string, string> = {
  get action() {
    return t("需处理")
  },
  get important() {
    return t("重要状态")
  },
  get low() {
    return t("其他信息")
  },
}

export function ReviewResults({ run }: { run: MailReviewRun }) {
  useLanguage()

  const panelRef = useRef<HTMLElement>(null),
    backRef = useRef<HTMLButtonElement>(null),
    listScroll = useRef(0),
    entryKey = useRef("")
  const inspect = (item: MailReviewItem, section: string) => {
    listScroll.current =
      panelRef.current?.closest(".info-sheet-body")?.scrollTop ?? 0
    entryKey.current = `${item.key}:${section}`
    setOpened(item.key)
    setSection(section)
    if (
      section === "original" &&
      (!item.message ||
        ["expired", "failed", "not_loaded"].includes(
          item.body_state || "not_loaded"
        ))
    )
      void readBody(item)
    requestAnimationFrame(() => {
      backRef.current?.focus()
      const body = panelRef.current?.closest(".info-sheet-body")
      if (body) body.scrollTop = 0
    })
  }
  const back = () => {
    setOpened(null)
    requestAnimationFrame(() => {
      const body = panelRef.current?.closest(".info-sheet-body")
      if (body) body.scrollTop = listScroll.current
      Array.from(
        panelRef.current?.querySelectorAll<HTMLButtonElement>(
          "[data-mail-inspect]"
        ) ?? []
      )
        .find((button) => button.dataset.mailInspect === entryKey.current)
        ?.focus({ preventScroll: true })
    })
  }
  const [category, setCategory] = useState("all")
  const scope = `${run.id}:${category}`
  const [loadedScope, setLoadedScope] = useState("")
  const loadedPages = useRef({ scope: "", count: 0 })
  const [items, setItems] = useState<MailReviewItem[]>([])
  const [next, setNext] = useState<number | null>(null)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState("")
  const [opened, setOpened] = useState<string | null>(null)
  const [section, setSection] = useState("evidence")
  const [bodyBusy, setBodyBusy] = useState<string | null>(null)
  const [bodyError, setBodyError] = useState<Record<string, string>>({})
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])
  const readBody = async (item: MailReviewItem) => {
    if (bodyBusy) return
    setOpened(item.key)
    setBodyBusy(item.key)
    setBodyError((old) => ({ ...old, [item.key]: "" }))
    try {
      const next = await api.mailReviewBody(run.id, item.uid)
      if (alive.current)
        setItems((old) => old.map((row) => (row.key === item.key ? next : row)))
    } catch (e) {
      if (alive.current)
        setBodyError((old) => ({ ...old, [item.key]: errorText(e) }))
    } finally {
      if (alive.current) setBodyBusy(null)
    }
  }
  const request = useRef({ sequence: 0 })
  const load = useCallback(
    async (cursor: number | null, selected = category) => {
      const sequence = ++request.current.sequence
      setBusy(true)
      setError("")
      try {
        const requestScope = `${run.id}:${selected}`
        const previousPages =
          loadedPages.current.scope === requestScope
            ? loadedPages.current.count
            : 0
        const desired = cursor === null ? Math.max(1, previousPages) : 1
        const result: { items: MailReviewItem[]; next: number | null } = {
          items: [],
          next: cursor,
        }
        let pages = 0
        do {
          const page = await api.mailReviewItems(
            run.id,
            result.next,
            selected === "all" ? null : selected
          )
          if (sequence !== request.current.sequence) return
          result.items.push(...page.items)
          result.next = page.next
          pages++
          if (!page.items.length) break
        } while (result.next !== null && pages < desired)
        if (sequence === request.current.sequence) {
          loadedPages.current = {
            scope: requestScope,
            count: cursor === null ? pages : previousPages + pages,
          }
          setLoadedScope(requestScope)
          setItems((old) => {
            const fresh = result.items.map((row) =>
              row.body_state === "loaded"
                ? {
                    ...row,
                    message:
                      old.find((item) => item.key === row.key)?.message ??
                      row.message,
                  }
                : row
            )
            return Array.from(
              new Map(
                [...(cursor === null ? [] : old), ...fresh].map((row) => [
                  row.key,
                  row,
                ])
              ).values()
            )
          })
          setNext(result.next)
        }
      } catch (e) {
        if (sequence === request.current.sequence) setError(errorText(e))
      } finally {
        if (sequence === request.current.sequence) setBusy(false)
      }
    },
    [category, run.id]
  )
  useEffect(() => {
    let active = true
    const tracker = request.current
    queueMicrotask(() => {
      if (active) void load(null)
    })
    return () => {
      active = false
      tracker.sequence++
    }
  }, [load, run.completed, run.failed, run.state])
  const visibleItems = loadedScope === scope ? items : []
  const item = visibleItems.find((row) => row.key === opened)
  if (item)
    return (
      <section ref={panelRef} className="mail-inspection">
        <Button ref={backRef} variant="outline" size="sm" onClick={back}>
          <ArrowLeft data-icon="inline-start" />
          {t("返回结果列表")}
        </Button>
        <h3 className="mt-5 text-base font-medium break-words">
          {item.analysis?.presentation?.title ||
            (item.header || item.message)?.subject ||
            t("无主题")}
        </h3>
        <p className="form-hint mt-2">
          {item.analysis?.presentation?.sender ||
            (item.header || item.message)?.from}{" "}
          · {mailLocalTime((item.header || item.message)?.date)}
        </p>
        {item.analysis?.presentation?.body.trim() && (
          <section className="mt-5">
            <p className="detail-label">{t("邮件译文")}</p>
            <p className="detail-original">
              <MessageText text={item.analysis.presentation.body} />
            </p>
            <p className="form-hint mt-2">
              {t("译文基于可读取的正文片段，原文保留供核对。")}
            </p>
          </section>
        )}
        <Tabs
          className="mt-5"
          value={section}
          onValueChange={(value) => {
            setSection(value)
            if (
              value === "original" &&
              (!item.message ||
                ["expired", "failed", "not_loaded"].includes(
                  item.body_state || "not_loaded"
                ))
            )
              void readBody(item)
          }}
        >
          <TabsList aria-label={t("邮件详情内容")}>
            <TabsTrigger value="evidence">{t("判断依据")}</TabsTrigger>
            <TabsTrigger value="original">{t("邮件原文")}</TabsTrigger>
            <TabsTrigger value="reference">{t("来源信息")}</TabsTrigger>
          </TabsList>
          <TabsContent value="evidence">
            <div className="review-evidence-content">
              {item.analysis ? (
                <>
                  <p>{item.analysis.reason}</p>
                  <blockquote>{item.analysis.evidence}</blockquote>
                </>
              ) : (
                <p>{t("暂无分析依据。")}</p>
              )}
            </div>
          </TabsContent>
          <TabsContent value="original">
            {" "}
            {bodyBusy === item.key ? (
              <p role="status">
                {item.body_state === "expired"
                  ? t("本地正文已清理，正在从邮箱重新读取…")
                  : t("正在只读加载正文…")}
              </p>
            ) : bodyError[item.key] || item.body_state === "failed" ? (
              <div>
                <p role="alert" className="text-destructive">
                  {t("原文加载失败：")}
                  {systemText(bodyError[item.key] || item.body_error)}
                </p>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void readBody(item)}
                >
                  {t("重试加载正文")}
                </Button>
              </div>
            ) : item.body_state === "missing" ? (
              <p role="status">{t("邮件已从服务器移除，无法加载正文。")}</p>
            ) : item.body_state === "no_text" ? (
              <p>
                {t("此邮件没有可读取的文本正文，可能仅包含附件；未读取附件。")}
              </p>
            ) : item.body_state === "unreadable" ? (
              <p>{t("正文编码暂不受支持，请在邮箱客户端查看原邮件。")}</p>
            ) : item.message ? (
              <pre className="code-block mail-original">
                <MessageText
                  text={
                    mailBodyDisplay(item.message.body) || t("此邮件正文为空。")
                  }
                />
              </pre>
            ) : (
              <p>
                {t("正文尚未加载。")}
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void readBody(item)}
                >
                  {t("加载正文")}
                </Button>
              </p>
            )}
            <p className="form-hint mt-2">
              {t(
                "只读显示受限文本片段，不加载附件或远程图片；此操作不调用 AI。"
              )}
            </p>
          </TabsContent>
          <TabsContent value="reference">
            <p className="form-hint break-all">
              {run.account_label || run.source_name} · {run.mailbox} ·
              UIDVALIDITY {run.uid_validity} · UID {item.uid}
              <br />
              {t("原始时间：")}
              {(item.header || item.message)?.date || t("未提供")}
            </p>
          </TabsContent>
        </Tabs>
      </section>
    )
  return (
    <section ref={panelRef} className="mail-results">
      <div className="mail-results-toolbar">
        <ChoiceField
          label={t("分类")}
          value={category}
          onChange={setCategory}
          options={[
            { value: "all", label: t("全部") },
            ...Object.entries(categories).map(([value, label]) => ({
              value,
              label,
            })),
          ]}
        />
        <BusyButton
          size="sm"
          variant="outline"
          busy={busy}
          onClick={() => void load(null)}
        >
          <RotateCw data-icon="inline-start" />
          {t("刷新结果")}
        </BusyButton>
      </div>
      {error && (
        <p role="alert" className="review-action-error mt-3">
          {systemText(error)}
        </p>
      )}
      {loadedScope === scope && !error && !visibleItems.length && (
        <p className="form-hint mt-4">
          {run.total === 0
            ? t("这个范围内没有邮件。")
            : t(
                "暂无可展示的该分类结果。营销邮件已隐藏；未分析邮件会在分析后显示。"
              )}
        </p>
      )}
      {visibleItems.map((item) => (
        <article className="mail-result" key={item.key}>
          <div className="mail-result-heading">
            <h3>
              {item.header || item.message
                ? item.analysis?.presentation?.title ||
                  (item.header || item.message)!.subject.trim() ||
                  t("无主题")
                : item.body_state === "missing"
                  ? t("邮件已从服务器移除")
                  : item.body_state === "expired"
                    ? t("标题已按保留规则清理")
                    : t("标题暂不可读")}
            </h3>
            <Badge variant="outline">
              {item.state === "working"
                ? t("分析中")
                : item.analysis
                  ? item.analysis.purpose?.kind === "verification_code"
                    ? t("历史验证码")
                    : categories[item.analysis.category]
                  : item.state === "expired"
                    ? t("内容已清理")
                    : item.state === "failed"
                      ? t("待重试")
                      : t("待分析")}
            </Badge>
          </div>
          <div className="mail-result-meta">
            <span>
              {item.analysis?.presentation?.sender ||
                (item.header || item.message)?.from ||
                t("发件人未提供")}
            </span>
            <time>{mailLocalTime((item.header || item.message)?.date)}</time>
          </div>
          {item.analysis && (
            <div className="mail-result-analysis">
              {item.analysis.basis === "headers" && (
                <p className="form-hint">
                  {t("正文不可用 · 仅标题与发件人分析")}
                </p>
              )}
              <p className="mail-result-summary">{item.analysis.summary}</p>
              {item.analysis.basis !== "headers" &&
                visibleDeadline(item.analysis.deadline) && (
                  <p className="mail-result-deadline">
                    {t("截止：")}
                    {visibleDeadline(item.analysis.deadline)}
                  </p>
                )}
            </div>
          )}
          {item.error && (
            <p role="alert" className="review-action-error">
              {systemText(item.error)}
            </p>
          )}
          {(item.reminded_at || item.notification_job) && (
            <p className="form-hint">
              {item.reminded_at
                ? t("已播报：{0}", [fullTime(item.reminded_at)])
                : t("已有实时提醒记录")}
            </p>
          )}
          <div className="flex flex-wrap gap-2">
            {item.analysis && (
              <Button
                size="sm"
                variant="ghost"
                data-mail-inspect={`${item.key}:evidence`}
                onClick={() => inspect(item, "evidence")}
              >
                {t("判断依据")}
              </Button>
            )}
            <Button
              size="sm"
              variant="ghost"
              data-mail-inspect={`${item.key}:original`}
              onClick={() => inspect(item, "original")}
            >
              {t("查看原文")}
              <ArrowRight data-icon="inline-end" />
            </Button>
          </div>
        </article>
      ))}
      {loadedScope === scope && next !== null && (
        <BusyButton
          className="mt-4"
          variant="outline"
          busy={busy}
          onClick={() => void load(next)}
        >
          {t("加载更多")}
        </BusyButton>
      )}
    </section>
  )
}
