import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Protect the workspace while leaving background speech and playback controls available.
import { useState, type FormEvent } from "react"
import { Camera, LockKeyhole } from "lucide-react"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText } from "@/lib/presentation"
import { BusyButton, TextField } from "@/components/oris/form-controls"
import { Alert, AlertDescription } from "@/components/ui/alert"

export function HistoryLock() {
  useLanguage()

  const { snapshot, refresh } = useWorkspace()
  const [password, setPassword] = useState("")
  const [busy, setBusy] = useState<"password" | "camera" | null>(null)
  const [error, setError] = useState("")
  const unlock = async (method: "password" | "camera") => {
    if (busy) return
    setBusy(method)
    setError("")
    try {
      if (method === "camera") await api.unlockHistoryFace()
      else await api.unlockHistory(password)
      setPassword("")
      if (!(await refresh())) setError(t("已验证，但未能刷新工作区，请重试。"))
    } catch (failure) {
      setError(errorText(failure))
    } finally {
      setBusy(null)
    }
  }
  const submit = (event: FormEvent) => {
    event.preventDefault()
    if (password) void unlock("password")
  }
  return (
    <section
      className="mx-auto flex w-full max-w-md flex-col gap-5 py-12"
      aria-label={t("客户端已锁定")}
    >
      <LockKeyhole className="size-8 text-muted-foreground" />
      <div>
        <h2 className="section-heading">{t("解锁 ORIS")}</h2>
        <p className="section-description">
          {t("解锁后查看消息和设置。接收消息与自动播报仍按当前规则运行。")}
        </p>
      </div>
      {(error || snapshot.history_lock.error) && (
        <Alert variant="destructive">
          <AlertDescription role="alert">
            {systemText(error || snapshot.history_lock.error)}
          </AlertDescription>
        </Alert>
      )}
      <form onSubmit={submit} className="flex flex-col gap-4">
        <TextField
          label={t("ORIS 密码")}
          type="password"
          autoComplete="current-password"
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          disabled={Boolean(busy)}
          required
          autoFocus
        />
        <BusyButton
          type="submit"
          busy={busy === "password"}
          disabled={!password || Boolean(busy)}
        >
          {t("解锁客户端")}
        </BusyButton>
      </form>
      {snapshot.presence.enrolled &&
        snapshot.capabilities?.history_face_unlock !== false && (
          <BusyButton
            variant="outline"
            busy={busy === "camera"}
            disabled={Boolean(busy)}
            onClick={() => void unlock("camera")}
          >
            <Camera data-icon="inline-start" />
            {t("通过摄像头解锁")}
          </BusyButton>
        )}
    </section>
  )
}
