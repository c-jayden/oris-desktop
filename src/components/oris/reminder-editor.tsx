import {
  FieldGroup,
  Field,
  FieldSet,
  FieldLegend,
  FieldDescription,
} from "@/components/ui/field"
import { useState } from "react"
import { ArrowLeft, Check, LoaderCircle, Plus, X } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Textarea } from "@/components/ui/textarea"
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
} from "@/components/ui/sheet"
import { Alert, AlertTitle, AlertDescription } from "@/components/ui/alert"
import { ChoiceField } from "@/components/oris/form-controls"
import { api } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import { appLocale, t } from "@/lib/i18n"
import {
  localInputDate,
  scheduleLabel,
  type ReminderBatch,
  type ReminderPreview,
  type ReminderPlan,
  type ReminderSchedule,
} from "@/lib/reminders"

export function ReminderEditor({
  mode,
  plan,
  onClose,
  onCreated,
}: {
  mode: "manual" | "ai"
  plan?: ReminderPlan | null
  onClose: () => void
  onCreated: () => Promise<void>
}) {
  const { perform, pending, snapshot } = useWorkspace()
  const initial = plan?.schedule
  const [timezone] = useState(
    initial?.kind === "daily"
      ? initial.timezone
      : Intl.DateTimeFormat().resolvedOptions().timeZone || "Asia/Shanghai"
  )
  const [title, setTitle] = useState(plan?.title || "")
  const [text, setText] = useState(
    plan && plan.text !== plan.title ? plan.text : ""
  )
  const [repeat, setRepeat] = useState<string>(initial?.kind || "once")
  const [at, setAt] = useState(() =>
    initial?.kind === "daily"
      ? `${initial.starts_on}T09:00`
      : initial
        ? localInputDate(
            new Date(initial.kind === "once" ? initial.at : initial.start_at)
          )
        : localInputDate(new Date(Date.now() + 30 * 60_000))
  )
  const [times, setTimes] = useState(
    initial?.kind === "daily" ? [...initial.times] : ["09:00"]
  )
  const minutes = initial?.kind === "interval" ? initial.every_minutes : 120
  const initialUnit = minutes % 1440 === 0 ? 1440 : minutes % 60 === 0 ? 60 : 1
  const [interval, setIntervalValue] = useState(minutes / initialUnit)
  const [unit, setUnit] = useState(String(initialUnit))
  const [end, setEnd] = useState(
    plan?.end?.count && plan.end.until
      ? "both"
      : plan?.end?.count
        ? "count"
        : plan?.end?.until
          ? "until"
          : "never"
  )
  const [count, setCount] = useState(plan?.end?.count || 7)
  const [until, setUntil] = useState(() => {
    if (plan?.end?.until) return localInputDate(new Date(plan.end.until))
    const date = new Date(Date.now() + 7 * 86400_000)
    date.setHours(23, 59, 0, 0)
    return localInputDate(date)
  })
  const [description, setDescription] = useState("")
  const [clarification, setClarification] = useState("")
  const [questions, setQuestions] = useState<string[]>([])
  const [preview, setPreview] = useState<ReminderPreview | null>(null)
  const [error, setError] = useState("")
  const [batchId] = useState(() => crypto.randomUUID())
  const generating = pending.has("reminder-draft")
  const busy =
    generating ||
    pending.has("reminder-preview") ||
    pending.has("reminder-create")
  const parseIso = (value: string, label: string) => {
    const parsed = new Date(value)
    if (!value.trim() || Number.isNaN(parsed.getTime())) throw new Error(label)
    return parsed.toISOString()
  }
  const build = (): ReminderBatch => {
    if (repeat === "interval" && (!Number.isInteger(interval) || interval < 1))
      throw new Error(t("请输入大于 0 的整数间隔"))
    if (
      repeat !== "once" &&
      (end === "count" || end === "both") &&
      (!Number.isInteger(count) || count < 1)
    )
      throw new Error(t("总次数必须为大于 0 的整数"))
    if (plan && (end === "count" || end === "both") && count <= plan.emitted)
      throw new Error(t("总次数必须大于已安排的 {0} 次", [plan.emitted]))
    if (repeat === "daily" && !/^\d{4}-\d{2}-\d{2}/.test(at))
      throw new Error(t("请填写有效的开始日期"))
    const schedule: ReminderSchedule =
      repeat === "daily"
        ? {
            kind: "daily",
            timezone,
            starts_on: at.slice(0, 10),
            times,
          }
        : repeat === "interval"
          ? {
              kind: "interval",
              start_at: parseIso(at, t("请填写有效的开始时间")),
              every_minutes: interval * Number(unit),
            }
          : { kind: "once", at: parseIso(at, t("请填写有效的提醒时间")) }
    return {
      version: 1,
      batch_id: batchId,
      plans: [
        {
          key: plan?.key || "manual",
          title: title.trim(),
          text: text.trim() || title.trim(),
          schedule,
          end:
            repeat === "once"
              ? undefined
              : end === "both"
                ? { count, until: parseIso(until, t("请填写有效的结束时间")) }
                : end === "count"
                  ? { count }
                  : end === "until"
                    ? { until: parseIso(until, t("请填写有效的结束时间")) }
                    : undefined,
        },
      ],
    }
  }
  const inspect = () => {
    setError("")
    void perform(
      mode === "ai" ? "reminder-draft" : "reminder-preview",
      async () => {
        try {
          if (mode === "ai") {
            const draft = await api.draftReminders(
              description,
              clarification,
              Intl.DateTimeFormat().resolvedOptions().timeZone ||
                "Asia/Shanghai",
              batchId
            )
            setQuestions(draft.questions || [])
            if (draft.batch && draft.preview)
              setPreview({ batch: draft.batch, preview: draft.preview })
          } else setPreview(await api.previewReminderBatch(build()))
        } catch (error) {
          setError(errorText(error))
        }
      }
    )
  }
  const create = () => {
    if (!preview) return
    setError("")
    void perform("reminder-create", async () => {
      try {
        if (plan)
          await api.updateReminderPlan(
            plan.id,
            preview.batch.plans[0],
            plan.revision ?? 0
          )
        else await api.createReminderBatch(preview.batch)
        await onCreated()
        onClose()
      } catch (error) {
        setError(errorText(error))
      }
    })
  }
  return (
    <Sheet
      open
      onOpenChange={(open) => {
        if (!open && !busy) onClose()
      }}
    >
      <SheetContent
        className="reminder-editor"
        onInteractOutside={(event) => event.preventDefault()}
      >
        <SheetHeader className="pr-10">
          <SheetTitle>
            {preview
              ? t(plan ? "确认修改" : "确认提醒计划")
              : mode === "manual"
                ? t(plan ? "编辑提醒" : "新建提醒")
                : t("一句话创建")}
          </SheetTitle>
          <SheetDescription>
            {plan
              ? t(
                  "修改后续的时间、内容或结束条件，保留已产生的提醒和历史记录。"
                )
              : preview
                ? t("确认时间和次数后，整批创建。不会立即播报。")
                : mode === "manual"
                  ? t("先写下要提醒的事，再选择什么时候重复。")
                  : t("直接描述要提醒的事、重复频率，以及持续到什么时候。")}
          </SheetDescription>
        </SheetHeader>
        <div className="reminder-editor-body">
          {plan && (
            <p className="form-hint mb-5">
              {t(
                "修改只影响后续提醒，已产生或已延后的当次提醒保持不变。已安排 {0} 次，总次数包含这些次数。",
                [plan.emitted]
              )}
            </p>
          )}
          {preview ? (
            <div className="reminder-preview-list">
              {preview.preview.map(({ plan, next_at }) => (
                <article key={plan.key}>
                  <h3>{plan.title}</h3>
                  <p>{scheduleLabel(plan.schedule)}</p>
                  <p>
                    {t("首次提醒：{0}", [
                      new Date(next_at).toLocaleString(appLocale()),
                    ])}
                  </p>
                  {plan.end?.count && (
                    <p>{t("共 {0} 次提醒", [plan.end.count])}</p>
                  )}
                  {plan.end?.until && (
                    <p>
                      {t("结束于 {0}", [
                        new Date(plan.end.until).toLocaleString(appLocale()),
                      ])}
                    </p>
                  )}
                  {!plan.end?.count && !plan.end?.until && (
                    <p>
                      {plan.schedule.kind === "once"
                        ? t("只提醒一次")
                        : t("一直重复，未设置结束时间")}
                    </p>
                  )}
                  <p className="reminder-preview-text">{plan.text}</p>
                </article>
              ))}
              <p className="form-hint">
                {t("次数表示安排提醒的次数；播报或完成提醒不代表已经服药。")}
              </p>
            </div>
          ) : mode === "manual" ? (
            <FieldGroup className="reminder-fields">
              <Field>
                <label>
                  {t("提醒什么")}
                  <Input
                    autoFocus
                    value={title}
                    maxLength={100}
                    placeholder={t("例如：整理明天要带的资料")}
                    onChange={(event) => setTitle(event.target.value)}
                  />
                </label>
              </Field>
              <ChoiceField
                label={t("重复")}
                value={repeat}
                onChange={setRepeat}
                options={[
                  { value: "once", label: t("不重复") },
                  { value: "daily", label: t("每天固定时刻") },
                  { value: "interval", label: t("每隔一段时间") },
                ]}
              />
              <Field>
                <label>
                  {repeat === "daily" ? t("开始日期") : t("开始时间")}
                  <Input
                    type={repeat === "daily" ? "date" : "datetime-local"}
                    value={repeat === "daily" ? at.slice(0, 10) : at}
                    onChange={(event) =>
                      setAt(
                        repeat === "daily"
                          ? `${event.target.value}T09:00`
                          : event.target.value
                      )
                    }
                  />
                </label>
              </Field>
              {repeat === "daily" && (
                <FieldSet>
                  <FieldLegend>{t("每天的提醒时刻")}</FieldLegend>
                  <div className="reminder-times">
                    {times.map((value, index) => (
                      <div key={index}>
                        <Input
                          aria-label={t("时刻 {0}", [index + 1])}
                          type="time"
                          value={value}
                          onChange={(event) =>
                            setTimes(
                              times.map((old, i) =>
                                i === index ? event.target.value : old
                              )
                            )
                          }
                        />
                        {times.length > 1 && (
                          <Button
                            variant="ghost"
                            size="icon"
                            aria-label={t("移除此时刻")}
                            onClick={() =>
                              setTimes(times.filter((_, i) => i !== index))
                            }
                          >
                            <X />
                          </Button>
                        )}
                      </div>
                    ))}
                  </div>
                  <Button
                    variant="ghost"
                    size="sm"
                    disabled={times.length >= 24}
                    onClick={() => setTimes([...times, "20:00"])}
                  >
                    <Plus />
                    {t("添加时刻")}
                  </Button>
                </FieldSet>
              )}
              {repeat === "interval" && (
                <div className="reminder-interval">
                  <Field>
                    <label>
                      {t("每隔")}
                      <Input
                        type="number"
                        min={1}
                        value={interval}
                        onChange={(event) =>
                          setIntervalValue(Number(event.target.value))
                        }
                      />
                    </label>
                  </Field>
                  <ChoiceField
                    label={t("单位")}
                    value={unit}
                    onChange={setUnit}
                    options={[
                      { value: "1", label: t("分钟") },
                      { value: "60", label: t("小时") },
                      { value: "1440", label: t("天") },
                    ]}
                  />
                </div>
              )}
              {repeat !== "once" && (
                <>
                  <ChoiceField
                    label={t("重复到")}
                    value={end}
                    onChange={setEnd}
                    options={[
                      { value: "never", label: t("一直重复") },
                      { value: "count", label: t("指定次数") },
                      { value: "until", label: t("指定日期和时间") },
                      { value: "both", label: t("次数或截止时间，先到为止") },
                    ]}
                  />
                  {(end === "count" || end === "both") && (
                    <Field>
                      <label>
                        {t("共提醒几次")}
                        <Input
                          type="number"
                          min={(plan?.emitted ?? 0) + 1}
                          max={10000}
                          value={count}
                          onChange={(event) =>
                            setCount(Number(event.target.value))
                          }
                        />
                      </label>
                      <FieldDescription>
                        {t("每天多次时，每个时刻各算一次。")}
                      </FieldDescription>
                    </Field>
                  )}
                  {(end === "until" || end === "both") && (
                    <Field>
                      <label>
                        {t("截止日期和时间")}
                        <Input
                          type="datetime-local"
                          value={until}
                          onChange={(event) => setUntil(event.target.value)}
                        />
                      </label>
                    </Field>
                  )}
                </>
              )}
              <Field>
                <label>
                  {t("播报内容（可选）")}
                  <Textarea
                    value={text}
                    maxLength={1000}
                    placeholder={t("留空时播报提醒标题")}
                    onChange={(event) => setText(event.target.value)}
                  />
                </label>
              </Field>
            </FieldGroup>
          ) : (
            <FieldGroup className="reminder-fields">
              <Field>
                <label>
                  {t("告诉 ORIS 你的安排")}
                  <Textarea
                    autoFocus
                    className="reminder-description"
                    value={description}
                    disabled={busy}
                    maxLength={6000}
                    placeholder={t(
                      "例如：每天早上9点提醒整理资料，到月底结束。另外每隔4小时提醒休息，共7次。"
                    )}
                    onChange={(event) => {
                      setDescription(event.target.value)
                      setQuestions([])
                      if (!event.target.value.trim()) setClarification("")
                      setError("")
                    }}
                  />
                </label>
                <FieldDescription>
                  {t("使用已配置的 AI：{0}", [
                    snapshot.settings.summary.model || t("尚未配置"),
                  ])}
                </FieldDescription>
              </Field>
              {(questions.length > 0 || clarification.length > 0) && (
                <>
                  {questions.length > 0 && (
                    <Alert>
                      <AlertTitle>{t("还需要确认")}</AlertTitle>
                      <AlertDescription>
                        <ul>
                          {questions.map((question) => (
                            <li key={question}>{question}</li>
                          ))}
                        </ul>
                      </AlertDescription>
                    </Alert>
                  )}
                  <Field>
                    <label>
                      {t("补充信息")}
                      <Textarea
                        value={clarification}
                        disabled={busy}
                        maxLength={6000}
                        placeholder={t("例如：早餐后通常是8点半，从明天开始。")}
                        onChange={(event) =>
                          setClarification(event.target.value)
                        }
                      />
                    </label>
                  </Field>
                </>
              )}
              <p className="form-hint">
                {t(
                  "仅将这里的描述、补充信息和当前时间发送给已配置的 AI，不读取你的邮件或短信。生成后先预览，确认后才创建。"
                )}
              </p>
              {generating && (
                <p role="status" className="text-sm text-muted-foreground">
                  {t("AI 正在整理安排，尚未创建任何提醒。")}
                </p>
              )}
            </FieldGroup>
          )}
          {error && (
            <p className="text-sm text-destructive" role="alert">
              {error}
            </p>
          )}
        </div>
        <div className="reminder-editor-footer">
          {preview ? (
            <>
              <Button
                variant="ghost"
                disabled={busy}
                onClick={() => setPreview(null)}
              >
                <ArrowLeft />
                {t("返回修改")}
              </Button>
              <Button disabled={busy} onClick={create}>
                <Check />
                {plan
                  ? t("保存修改")
                  : t("创建 {0} 项计划", [preview.preview.length])}
              </Button>
            </>
          ) : (
            <>
              <Button variant="ghost" disabled={busy} onClick={onClose}>
                {t("取消")}
              </Button>
              <Button
                disabled={
                  busy ||
                  (mode === "manual"
                    ? !title.trim()
                    : !description.trim() ||
                      (questions.length > 0 && !clarification.trim()))
                }
                onClick={inspect}
              >
                {generating && (
                  <LoaderCircle
                    className="animate-spin"
                    data-icon="inline-start"
                  />
                )}
                {generating
                  ? t("正在整理…")
                  : mode === "ai"
                    ? t(questions.length ? "补充并重新生成" : "生成提醒计划")
                    : t("预览计划")}
              </Button>
            </>
          )}
        </div>
      </SheetContent>
    </Sheet>
  )
}
