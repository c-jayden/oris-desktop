import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Password drafts exist only while the editor is mounted; backend authorization is unchanged.
import { useRef, useState } from "react"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Alert, AlertDescription } from "@/components/ui/alert"
import {
  Dialog,
  DialogTrigger,
  DialogContent,
  DialogHeader,
  DialogTitle,
  DialogDescription,
  DialogFooter,
} from "@/components/ui/dialog"
import { BusyButton, TextField } from "@/components/oris/form-controls"

function PasswordEditor({
  enabled,
  onSaved,
  onBusy,
  onClosed,
}: {
  enabled: boolean
  onSaved: () => void
  onBusy: (busy: boolean) => void
  onClosed: (event: Event) => void
}) {
  useLanguage()

  const { refresh, confirm } = useWorkspace()
  const [password, setPassword] = useState(""),
    [repeated, setRepeated] = useState("")
  const [error, setError] = useState(""),
    [busy, setBusy] = useState(false)
  return (
    <DialogContent onCloseAutoFocus={onClosed}>
      <DialogHeader>
        <DialogTitle>
          {enabled ? t("修改客户端密码") : t("设置客户端密码")}
        </DialogTitle>
        <DialogDescription>{t("密码需为 8–256 个字符。")}</DialogDescription>
      </DialogHeader>
      <form
        onSubmit={async (event) => {
          event.preventDefault()
          if (password !== repeated) {
            setError(t("两次输入的密码不一致。"))
            return
          }
          if (
            Array.from(password).length < 8 ||
            Array.from(password).length > 256
          ) {
            setError(t("密码须为 8–256 个字符。"))
            return
          }
          if (busy) return
          setBusy(true)
          onBusy(true)
          setError("")
          try {
            await api.configureHistoryPassword(password)
            setPassword("")
            setRepeated("")
            await refresh()
            onSaved()
          } catch (e) {
            setError(errorText(e))
          } finally {
            setBusy(false)
            onBusy(false)
          }
        }}
      >
        <div className="flex flex-col gap-4">
          <TextField
            label={enabled ? t("新密码") : t("设置密码")}
            type="password"
            autoComplete="new-password"
            required
            value={password}
            disabled={busy}
            onChange={(e) => setPassword(e.target.value)}
            autoFocus
          />
          <TextField
            label={t("再次输入密码")}
            type="password"
            autoComplete="new-password"
            required
            value={repeated}
            disabled={busy}
            onChange={(e) => setRepeated(e.target.value)}
          />
          {error && (
            <Alert variant="destructive" role="alert">
              <AlertDescription>{systemText(error)}</AlertDescription>
            </Alert>
          )}
        </div>
        <DialogFooter className="mt-6">
          {enabled && (
            <Button
              type="button"
              variant="destructive"
              disabled={busy}
              className="mr-auto"
              onClick={() =>
                confirm({
                  title: t("移除客户端密码？"),
                  description: t("之后打开 ORIS 将直接显示消息和设置。"),
                  label: t("移除密码"),
                  destructive: true,
                  onConfirm: async () => {
                    await api.configureHistoryPassword("")
                    onSaved()
                  },
                })
              }
            >
              {t("移除密码")}
            </Button>
          )}
          <Button
            type="button"
            variant="outline"
            disabled={busy}
            onClick={onSaved}
          >
            {t("取消")}
          </Button>
          <BusyButton type="submit" busy={busy}>
            {t("保存")}
          </BusyButton>
        </DialogFooter>
      </form>
    </DialogContent>
  )
}
export function HistoryLockSettings() {
  useLanguage()

  const { snapshot } = useWorkspace()
  const [open, setOpen] = useState(false),
    [busy, setBusy] = useState(false),
    [mounted, setMounted] = useState(false)
  const openRef = useRef(false)
  const [session, setSession] = useState(0)
  const changeOpen = (value: boolean) => {
    openRef.current = value
    if (value) {
      setSession((n) => n + 1)
      setMounted(true)
    }
    setOpen(value)
  }
  return (
    <section className="flex flex-col gap-4">
      <div className="settings-section-intro">
        <h3 className="section-heading">{t("客户端密码")}</h3>
        <p className="section-description">
          {t("保护消息和设置的查看，不影响后台接收与播报。")}
        </p>
      </div>
      <Dialog
        open={open}
        onOpenChange={(value) => {
          if (!busy) changeOpen(value)
        }}
      >
        <DialogTrigger asChild>
          <Button variant="outline" className="self-start">
            {snapshot.history_lock.enabled ? t("修改密码") : t("设置密码")}
          </Button>
        </DialogTrigger>
        {mounted && (
          <PasswordEditor
            key={session}
            enabled={snapshot.history_lock.enabled}
            onSaved={() => changeOpen(false)}
            onBusy={setBusy}
            onClosed={(event) => {
              if (openRef.current) event.preventDefault()
              else setMounted(false)
            }}
          />
        )}
      </Dialog>
    </section>
  )
}
