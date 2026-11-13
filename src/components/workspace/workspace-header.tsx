import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Show the current page title alongside shared refresh, manual speech and mute actions.
import { BusyButton } from "@/components/oris/form-controls"
import { Button } from "@/components/ui/button"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { LockKeyhole, Plus, RefreshCw, Volume2, VolumeX } from "lucide-react"

import { pages } from "./navigation"

export function WorkspaceHeader({
  page,
  onSpeak,
}: {
  page: (typeof pages)[number]
  onSpeak: () => void
}) {
  useLanguage()
  const { snapshot, pending, perform } = useWorkspace()
  const locked = snapshot.history_lock.locked
  const currentPage = page
  return (
    <header className="topbar">
      <div>
        <h1 className="page-title">{locked ? "ORIS" : currentPage.title}</h1>
        <p className="page-subtitle">
          {locked
            ? t("客户端已锁定，声音服务继续运行。")
            : currentPage.description}
        </p>
      </div>
      <div className="topbar-actions">
        {currentPage.id !== "reminders" && (
          <BusyButton
            variant="outline"
            busy={pending.has("check-and-speak") || snapshot.refresh.running}
            onClick={() => void perform("check-and-speak", api.checkAndSpeak)}
          >
            <RefreshCw data-icon="inline-start" />
            {t("检查并播报")}
          </BusyButton>
        )}
        {!locked && (
          <>
            {currentPage.id !== "reminders" && (
              <Button variant="outline" onClick={onSpeak}>
                <Plus data-icon="inline-start" />
                {t("说一句话")}
              </Button>
            )}
            {snapshot.history_lock.enabled && (
              <Button
                variant="ghost"
                size="icon"
                aria-label={t("锁定客户端")}
                disabled={pending.has("history-lock")}
                onClick={() => void perform("history-lock", api.lockHistory)}
              >
                <LockKeyhole />
              </Button>
            )}
          </>
        )}
        <Button
          variant={snapshot.settings.muted ? "secondary" : "ghost"}
          size="icon"
          aria-label={snapshot.settings.muted ? t("恢复播报") : t("静音")}
          aria-pressed={snapshot.settings.muted}
          disabled={pending.has("mute")}
          onClick={() =>
            void perform("mute", () => api.setMuted(!snapshot.settings.muted))
          }
        >
          {snapshot.settings.muted ? <VolumeX /> : <Volume2 />}
        </Button>
      </div>
    </header>
  )
}
