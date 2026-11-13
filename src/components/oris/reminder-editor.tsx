import {
  FieldGroup,
  Field,
  FieldSet,
  FieldLegend,
  FieldDescription,
} from "@/components/ui/field"
import { useState } from "react"
import { ArrowLeft, Check, Copy, Plus, X } from "lucide-react"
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
import { ChoiceField } from "@/components/oris/form-controls"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { appLocale, t } from "@/lib/i18n"
import {
  aiInstructions,
  exampleBatch,
  localInputDate,
  scheduleLabel,
  type ReminderBatch,
  type ReminderPreview,
  type ReminderSchedule,
} from "@/lib/reminders"

export function ReminderEditor({
  mode,
  onClose,
  onCreated,
}: {
  mode: "manual" | "import"
  onClose: () => void
  onCreated: () => Promise<void>
}) {
  const { perform, pending } = useWorkspace()
  const [title, setTitle] = useState("")
  const [text, setText] = useState("")
  const [repeat, setRepeat] = useState("once")
  const [at, setAt] = useState(() =>
    localInputDate(new Date(Date.now() + 30 * 60_000))
  )
  const [times, setTimes] = useState(["09:00"])
  const [interval, setIntervalValue] = useState(2)
  const [unit, setUnit] = useState("60")
  const [end, setEnd] = useState("never")
  const [count, setCount] = useState(7)
  const [until, setUntil] = useState(() =>
    localInputDate(new Date(Date.now() + 7 * 86400_000))
  )
  const [jsonText, setJsonText] = useState("")
  const [anchors, setAnchors] = useState<Record<string, string>>({})
  const [preview, setPreview] = useState<ReminderPreview | null>(null)
  const [error, setError] = useState("")
  const [batchId] = useState(() => crypto.randomUUID())
  const busy = pending.has("reminder-preview") || pending.has("reminder-create")
  const missingAnchors = Array.from(
    new Set(
      [...jsonText.matchAll(/"@([a-zA-Z][\w-]*)"/g)].map((match) => match[1])
    )
  )
  const build = (): ReminderBatch => {
    if (mode === "import") {
      const parsed = JSON.parse(
        jsonText.replace(/^\s*```(?:json)?\s*/i, "").replace(/\s*```\s*$/, "")
      ) as ReminderBatch
      return {
        ...parsed,
        anchors: {
          ...parsed.anchors,
          ...Object.fromEntries(
            Object.entries(anchors).filter(([, value]) => value)
          ),
        },
      }
    }
    const schedule: ReminderSchedule =
      repeat === "daily"
        ? {
            kind: "daily",
            timezone:
              Intl.DateTimeFormat().resolvedOptions().timeZone ||
              "Asia/Shanghai",
            starts_on: at.slice(0, 10),
            times,
          }
        : repeat === "interval"
          ? {
              kind: "interval",
              start_at: new Date(at).toISOString(),
              every_minutes: interval * Number(unit),
            }
          : { kind: "once", at: new Date(at).toISOString() }
    return {
      version: 1,
      batch_id: batchId,
      plans: [
        {
          key: "manual",
          title: title.trim(),
          text: text.trim() || title.trim(),
          schedule,
          end:
            repeat === "once"
              ? undefined
              : end === "count"
                ? { count }
                : end === "until"
                  ? { until: new Date(until).toISOString() }
                  : undefined,
        },
      ],
    }
  }
  const inspect = () => {
    setError("")
    void perform("reminder-preview", async () => {
      try {
        setPreview(await api.previewReminderBatch(build()))
      } catch (error) {
        setError(
          error instanceof SyntaxError
            ? t("JSON 格式不正确，请检查后重试。")
            : String(error)
        )
        throw error
      }
    })
  }
  const create = () => {
    if (!preview) return
    void perform("reminder-create", async () => {
      await api.createReminderBatch(preview.batch)
      await onCreated()
      onClose()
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
              ? t("确认提醒计划")
              : mode === "manual"
                ? t("新建提醒")
                : t("导入 AI 计划")}
          </SheetTitle>
          <SheetDescription>
            {preview
              ? t("确认时间和次数后，整批创建。不会立即播报。")
              : mode === "manual"
                ? t("先写下要提醒的事，再选择什么时候重复。")
                : t("让 GPT 等 AI 整理计划，将生成的 JSON 粘贴到这里。")}
          </SheetDescription>
        </SheetHeader>
        <div className="reminder-editor-body">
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
                  <p>
                    {plan.end?.count
                      ? t("共 {0} 次提醒", [plan.end.count])
                      : plan.end?.until
                        ? t("结束于 {0}", [
                            new Date(plan.end.until).toLocaleString(
                              appLocale()
                            ),
                          ])
                        : plan.schedule.kind === "once"
                          ? t("只提醒一次")
                          : t("持续重复")}
                  </p>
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
                    label={t("结束条件")}
                    value={end}
                    onChange={setEnd}
                    options={[
                      { value: "never", label: t("持续重复") },
                      { value: "count", label: t("提醒指定次数后结束") },
                      { value: "until", label: t("在指定时间结束") },
                    ]}
                  />
                  {end === "count" && (
                    <Field>
                      <label>
                        {t("共提醒几次")}
                        <Input
                          type="number"
                          min={1}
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
                  {end === "until" && (
                    <Field>
                      <label>
                        {t("结束时间")}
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
              <div className="flex flex-wrap gap-2">
                <Button
                  variant="outline"
                  size="sm"
                  onClick={() =>
                    void perform(
                      "copy",
                      () => navigator.clipboard.writeText(aiInstructions()),
                      t("已复制")
                    )
                  }
                >
                  <Copy />
                  {t("复制给 AI 的格式说明")}
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setJsonText(JSON.stringify(exampleBatch(), null, 2))
                    setAnchors({})
                  }}
                >
                  {t("填入多时段示例")}
                </Button>
              </div>
              <Field>
                <label>
                  {t("AI 生成的计划 JSON")}
                  <Textarea
                    className="reminder-json"
                    value={jsonText}
                    spellCheck={false}
                    placeholder={
                      '{"version": 1, "batch_id": "…", "plans": […]}'
                    }
                    onChange={(event) => {
                      setJsonText(event.target.value)
                      setError("")
                    }}
                  />
                </label>
              </Field>
              {missingAnchors.map((anchor) => (
                <Field key={anchor}>
                  <label>
                    {anchor === "breakfast"
                      ? t("早餐后的提醒时刻")
                      : t("为 @{0} 指定时刻", [anchor])}
                    <Input
                      type="time"
                      value={anchors[anchor] || ""}
                      onChange={(event) =>
                        setAnchors({ ...anchors, [anchor]: event.target.value })
                      }
                    />
                  </label>
                  <FieldDescription>
                    {t("不会根据“早餐后”等描述自行猜测时刻。")}
                  </FieldDescription>
                </Field>
              ))}
              <p className="form-hint">
                {t(
                  "也可通过外部来源令牌调用 POST /v1/reminders/batch；相同批次重试不会重复创建。"
                )}
              </p>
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
                {t("创建 {0} 项计划", [preview.preview.length])}
              </Button>
            </>
          ) : (
            <>
              <Button variant="ghost" onClick={onClose}>
                {t("取消")}
              </Button>
              <Button
                disabled={
                  busy || (mode === "manual" ? !title.trim() : !jsonText.trim())
                }
                onClick={inspect}
              >
                {t("预览计划")}
              </Button>
            </>
          )}
        </div>
      </SheetContent>
    </Sheet>
  )
}
