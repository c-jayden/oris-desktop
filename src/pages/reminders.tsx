import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs"
import {
  Empty,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
  EmptyDescription,
} from "@/components/ui/empty"
import { cn } from "@/lib/utils"
import { useCallback, useEffect, useRef, useState } from "react"
import {
  Bell,
  CalendarClock,
  Check,
  Clock3,
  CircleHelp,
  Pause,
  Pencil,
  Play,
  Plus,
  Sparkles,
  Trash2,
} from "lucide-react"
import { Button } from "@/components/ui/button"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
  PopoverTitle,
  PopoverDescription,
} from "@/components/ui/popover"

import { ReminderEditor } from "@/components/oris/reminder-editor"
import { api, desktopAvailable, type Job } from "@/lib/api"
import { t, appLocale } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useWorkspace } from "@/lib/workspace"
import { scheduleLabel, type ReminderPlan } from "@/lib/reminders"

export function RemindersPage() {
  useLanguage()
  const { perform, pending, confirm, contentVersion } = useWorkspace()
  const mounted = useRef(false)
  const loadSeq = useRef(0)
  const [plans, setPlans] = useState<ReminderPlan[]>([])
  const [now, setNow] = useState(() => Date.now())
  const [jobs, setJobs] = useState<Job[]>([])
  const [error, setError] = useState("")
  const [view, setView] = useState<"plans" | "pending" | "ended">("plans")
  const [editor, setEditor] = useState<"manual" | "ai" | null>(null)
  const [editingPlan, setEditingPlan] = useState<ReminderPlan | null>(null)
  const load = useCallback(async () => {
    const seq = ++loadSeq.current
    try {
      const [plans, jobs] = desktopAvailable()
        ? await Promise.all([api.reminderPlans(), api.reminders()])
        : [[], []]
      if (!mounted.current || seq !== loadSeq.current) return
      setNow(Date.now())
      setPlans(plans)
      setJobs(jobs)
      setError("")
    } catch (error) {
      if (mounted.current && seq === loadSeq.current) setError(String(error))
    }
  }, [])
  useEffect(() => {
    mounted.current = true
    const initial = setTimeout(() => void load(), 0)
    const onVisible = () => {
      if (document.visibilityState === "visible") void load()
    }
    document.addEventListener("visibilitychange", onVisible)
    const timer = setInterval(() => {
      if (document.visibilityState === "visible") void load()
    }, 5000)
    return () => {
      mounted.current = false
      clearTimeout(initial)
      document.removeEventListener("visibilitychange", onVisible)
      clearInterval(timer)
    }
  }, [load])
  useEffect(() => {
    if (!contentVersion) return
    const timer = setTimeout(() => void load(), 0)
    return () => clearTimeout(timer)
  }, [contentVersion, load])
  const active = plans.filter(
    (plan) => !plan.cancelled && plan.next_at !== null
  )
  const ended = plans.filter((plan) => plan.cancelled || plan.next_at === null)
  const todo = jobs.filter(
    (job) =>
      !job.handled &&
      !job.deleted &&
      !["cancelled", "skipped", "expired"].includes(job.status)
  )
  const visible = view === "ended" ? ended : active
  const empty = view === "pending" ? !todo.length : !visible.length
  const act = (job: Job, action: "handled" | "snooze" | "cancel") =>
    void perform(`reminder:${job.id}`, async () => {
      await api.job(job.id, action)
      await load()
    })
  const planAct = (
    plan: ReminderPlan,
    action: "pause" | "resume" | "cancel"
  ) => {
    const save = async () => {
      await api.reminderPlanAction(plan.id, action)
      await load()
    }
    if (action === "cancel") {
      confirm({
        title: t("取消后续提醒？"),
        description: t(
          "这会停止此计划的后续安排。已产生的当次提醒仍可在“待处理”中完成或延后。"
        ),
        label: t("取消后续提醒"),
        onConfirm: save,
      })
    } else void perform(`plan:${plan.id}`, save)
  }
  return (
    <Tabs
      className="content-page reminders-page"
      value={view}
      onValueChange={(value) => setView(value as typeof view)}
    >
      <div className="reminder-toolbar">
        <TabsList className="reading-segment" aria-label={t("提醒视图")}>
          {(
            [
              ["plans", t("提醒计划"), active.length],
              ["pending", t("待处理"), todo.length],
              ["ended", t("已结束"), ended.length],
            ] as const
          ).map(([id, label, count]) => (
            <TabsTrigger key={id} value={id}>
              {label}
              {count > 0 && <span>{count}</span>}
            </TabsTrigger>
          ))}
        </TabsList>
        <div className="reminder-create-actions">
          <Popover>
            <PopoverTrigger asChild>
              <Button
                variant="ghost"
                size="icon-sm"
                aria-label={t("提醒规则")}
                title={t("提醒规则")}
              >
                <CircleHelp />
              </Button>
            </PopoverTrigger>
            <PopoverContent align="end">
              <PopoverTitle>{t("提醒规则")}</PopoverTitle>
              <PopoverDescription>
                {t(
                  "静音、离开或电脑休眠时保留待播提醒，恢复后继续。延后只影响当次，不改变重复计划。"
                )}
              </PopoverDescription>
            </PopoverContent>
          </Popover>

          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              setEditingPlan(null)
              setEditor("ai")
            }}
          >
            <Sparkles data-icon="inline-start" />
            {t("一句话创建")}
          </Button>
          <Button
            size="sm"
            onClick={() => {
              setEditingPlan(null)
              setEditor("manual")
            }}
          >
            <Plus data-icon="inline-start" />
            {t("新建提醒")}
          </Button>
        </div>
      </div>
      <TabsContent value={view}>
        {error && (
          <p className="text-sm text-destructive" role="alert">
            {error}
          </p>
        )}
        {empty ? (
          <Empty className="reminder-empty">
            <EmptyHeader>
              <EmptyMedia variant="icon">
                <CalendarClock />
              </EmptyMedia>
              <EmptyTitle>
                <h2>
                  {view === "pending"
                    ? t("没有待处理的提醒")
                    : view === "ended"
                      ? t("还没有结束的计划")
                      : t("让要记住的事，按时出现")}
                </h2>
              </EmptyTitle>
              <EmptyDescription>
                <p>
                  {view === "plans"
                    ? t(
                        "一次提醒、每天多个时刻，或每隔一段时间重复。也可以用一句话描述，让 AI 帮你安排。"
                      )
                    : view === "pending"
                      ? t(
                          "到时间的提醒会出现在这里。播报后，仍由你决定完成或稍后提醒。"
                        )
                      : t("取消或安排完全部次数的计划会保留在这里。")}
                </p>
              </EmptyDescription>
            </EmptyHeader>
            {view === "plans" && (
              <Button
                variant="outline"
                onClick={() => {
                  setEditingPlan(null)
                  setEditor("manual")
                }}
              >
                <Plus data-icon="inline-start" />
                {t("创建第一项提醒")}
              </Button>
            )}
          </Empty>
        ) : view === "pending" ? (
          <div className="reminder-list">
            {todo.map((job) => (
              <article key={job.id} className="reminder-row">
                <div className="reminder-row-symbol">
                  <Bell />
                </div>
                <div className="reminder-row-main">
                  <h3>{job.title || job.text}</h3>
                  <p>
                    {job.status === "completed"
                      ? t("已播报，待完成")
                      : job.ready_at > now
                        ? t("等待至 {0}", [
                            new Date(job.ready_at).toLocaleString(appLocale()),
                          ])
                        : job.wait_reason || t("等待播报")}
                  </p>
                </div>
                <div className="reminder-row-buttons">
                  <Button
                    size="sm"
                    variant="ghost"
                    disabled={pending.has(`reminder:${job.id}`)}
                    onClick={() => act(job, "snooze")}
                  >
                    <Clock3 />
                    {t("10 分钟后")}
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={pending.has(`reminder:${job.id}`)}
                    onClick={() => act(job, "handled")}
                  >
                    <Check data-icon="inline-start" />
                    {t("已完成")}
                  </Button>
                </div>
              </article>
            ))}
          </div>
        ) : (
          <div className="reminder-list">
            {visible.map((plan) => (
              <article
                key={plan.id}
                className={cn("reminder-row", plan.paused && "is-paused")}
              >
                <div className="reminder-row-symbol">
                  {plan.paused ? <Pause /> : <CalendarClock />}
                </div>
                <div className="reminder-row-main">
                  <h3>
                    {plan.title}
                    {plan.paused && (
                      <span className="reminder-paused-label">
                        {t("已暂停")}
                      </span>
                    )}
                  </h3>
                  <p>
                    {scheduleLabel(plan.schedule)}
                    {plan.end?.count
                      ? ` · ${t("已安排 {0} / {1} 次", [plan.emitted, plan.end.count])}`
                      : plan.schedule.kind !== "once" && !plan.end?.until
                        ? ` · ${t("持续重复")}`
                        : ""}
                  </p>
                  {plan.end?.until && (
                    <p>
                      {t("结束于 {0}", [
                        new Date(plan.end.until).toLocaleString(appLocale(), {
                          year: "numeric",
                          month: "2-digit",
                          day: "2-digit",
                          hour: "2-digit",
                          minute: "2-digit",
                        }),
                      ])}
                    </p>
                  )}
                </div>
                <div className="reminder-next">
                  <span>
                    {plan.cancelled
                      ? t("已取消")
                      : plan.next_at === null
                        ? t("已安排完")
                        : plan.paused
                          ? t("恢复后继续安排")
                          : t("下次提醒")}
                  </span>
                  {plan.next_at !== null && !plan.cancelled && !plan.paused && (
                    <time dateTime={new Date(plan.next_at).toISOString()}>
                      {new Date(plan.next_at).toLocaleString(appLocale(), {
                        month: "short",
                        day: "numeric",
                        hour: "2-digit",
                        minute: "2-digit",
                      })}
                    </time>
                  )}
                </div>
                {view !== "ended" && (
                  <div className="reminder-row-buttons">
                    <Button
                      variant="ghost"
                      size="icon"
                      aria-label={t("编辑 {0}", [plan.title])}
                      title={t("编辑提醒")}
                      onClick={() => {
                        setEditingPlan(plan)
                        setEditor("manual")
                      }}
                    >
                      <Pencil />
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      disabled={pending.has(`plan:${plan.id}`)}
                      aria-label={t(plan.paused ? "恢复 {0}" : "暂停 {0}", [
                        plan.title,
                      ])}
                      title={t(plan.paused ? "恢复计划" : "暂停计划")}
                      onClick={() =>
                        planAct(plan, plan.paused ? "resume" : "pause")
                      }
                    >
                      {plan.paused ? <Play /> : <Pause />}
                    </Button>
                    <Button
                      variant="ghost"
                      size="icon"
                      disabled={pending.has(`plan:${plan.id}`)}
                      aria-label={t("取消 {0} 的后续提醒", [plan.title])}
                      title={t("取消后续提醒")}
                      onClick={() => planAct(plan, "cancel")}
                    >
                      <Trash2 />
                    </Button>
                  </div>
                )}
              </article>
            ))}
          </div>
        )}
      </TabsContent>
      {editor && (
        <ReminderEditor
          mode={editor}
          plan={editingPlan}
          onClose={() => setEditor(null)}
          onCreated={load}
        />
      )}
    </Tabs>
  )
}
