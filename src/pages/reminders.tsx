import { useCallback, useEffect, useRef, useState } from "react"
import { Bell, Check, Clock3, Plus, Trash2 } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { api, desktopAvailable, type Job } from "@/lib/api"
import { t, appLocale } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useWorkspace } from "@/lib/workspace"

function initialTime() {
  const date = new Date(Date.now() + 30 * 60_000)
  date.setSeconds(0, 0)
  return new Date(date.getTime() - date.getTimezoneOffset() * 60_000)
    .toISOString()
    .slice(0, 16)
}

export function RemindersPage() {
  useLanguage()
  const { perform, pending, snapshot } = useWorkspace()
  const mounted = useRef(false)
  const [now, setNow] = useState(() => Date.now())
  const [items, setItems] = useState<Job[]>([])
  const [text, setText] = useState("")
  const [at, setAt] = useState(initialTime)
  const [error, setError] = useState("")
  const [showCompleted, setShowCompleted] = useState(false)
  const load = useCallback(async () => {
    try {
      const next = desktopAvailable() ? await api.reminders() : []
      if (!mounted.current) return
      setItems(next)
      setNow(Date.now())
      setError("")
    } catch (error) {
      if (mounted.current) setError(String(error))
    }
  }, [])
  useEffect(() => {
    mounted.current = true
    const initial = setTimeout(() => void load(), 0)
    const timer = setInterval(() => void load(), 5000)
    return () => {
      mounted.current = false
      clearTimeout(initial)
      clearInterval(timer)
    }
  }, [load])
  const act = (job: Job, action: "handled" | "snooze" | "cancel") =>
    void perform(`reminder:${job.id}`, async () => {
      await api.job(job.id, action)
      await load()
    })
  const visible = items
    .filter(
      (job) => showCompleted === (job.handled || job.status === "cancelled")
    )
    .sort((a, b) => a.ready_at - b.ready_at)
  return (
    <div className="content-page">
      <form
        className="flex flex-wrap items-end gap-3 border-b pb-6"
        onSubmit={(event) => {
          event.preventDefault()
          void perform("reminder-create", async () => {
            await api.createReminder(text, new Date(at).getTime())
            setText("")
            setAt(initialTime())
            await load()
          })
        }}
      >
        <label className="flex min-w-64 flex-1 flex-col gap-2 text-sm">
          {t("提醒内容")}
          <Input
            value={text}
            maxLength={1000}
            required
            placeholder={t("有什么事需要提醒你？")}
            onChange={(event) => setText(event.target.value)}
          />
        </label>
        <label className="flex flex-col gap-2 text-sm">
          {t("提醒时间")}
          <Input
            type="datetime-local"
            value={at}
            required
            onChange={(event) => setAt(event.target.value)}
          />
        </label>
        <Button disabled={pending.has("reminder-create") || !text.trim()}>
          <Plus />
          {t("添加提醒")}
        </Button>
        <p className="w-full text-sm text-muted-foreground">
          {t(
            "一次性提醒。到时间后等待你在场且声音可用再播报；电脑休眠或关机时无法提醒，恢复后继续等待。"
          )}
        </p>
      </form>
      {snapshot.presence.output_muted && (
        <p className="mt-4 text-sm" role="status">
          {t("系统或播报音量已静音，等待恢复声音")}
        </p>
      )}
      {error && (
        <p className="mt-4 text-destructive" role="alert">
          {error}
        </p>
      )}
      <div className="my-5 flex gap-2">
        <Button
          variant={!showCompleted ? "secondary" : "ghost"}
          onClick={() => setShowCompleted(false)}
        >
          {t("待完成")}
        </Button>
        <Button
          variant={showCompleted ? "secondary" : "ghost"}
          onClick={() => setShowCompleted(true)}
        >
          {t("已结束")}
        </Button>
      </div>
      {!visible.length ? (
        <div className="flex items-center gap-3 py-12 text-muted-foreground">
          <Bell className="size-5" />
          <p>
            {showCompleted
              ? t("还没有已结束的提醒")
              : t("暂时没有待完成的提醒")}
          </p>
        </div>
      ) : (
        <div className="divide-y">
          {visible.map((job) => (
            <div
              key={job.id}
              className="flex flex-wrap items-center gap-4 py-5"
            >
              <div className="min-w-48 flex-1">
                <p className="font-medium break-words">{job.text}</p>
                <p className="mt-1 text-sm text-muted-foreground">
                  {new Date(job.ready_at).toLocaleString(appLocale())} ·{" "}
                  {job.handled
                    ? t("已完成")
                    : job.status === "cancelled"
                      ? t("已取消")
                      : job.status === "completed"
                        ? t("已播报，待完成")
                        : job.ready_at > now
                          ? t("等待提醒时间")
                          : job.wait_reason || t("等待播报")}
                </p>
              </div>
              {!showCompleted && (
                <div className="flex flex-wrap gap-2">
                  <Button
                    size="sm"
                    variant="outline"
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
                    <Check />
                    {t("已完成")}
                  </Button>
                  <Button
                    size="icon"
                    variant="ghost"
                    aria-label={t("取消提醒")}
                    disabled={pending.has(`reminder:${job.id}`)}
                    onClick={() => act(job, "cancel")}
                  >
                    <Trash2 />
                  </Button>
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
