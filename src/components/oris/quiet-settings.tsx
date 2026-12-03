import { appLocale, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Configure mute, temporary mute, meeting protection, quiet hours and the ordinary-message merge delay.
import {
  BusyButton,
  NumberField,
  Preference,
  TextField,
} from "@/components/oris/form-controls"
import { Button } from "@/components/ui/button"
import { FieldGroup } from "@/components/ui/field"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { useState } from "react"

export function QuietSettings() {
  useLanguage()

  const { snapshot, pending, saveSettings, perform } = useWorkspace()
  const [start, setStart] = useState(snapshot.settings.quiet_start)
  const [end, setEnd] = useState(snapshot.settings.quiet_end)
  const [merge, setMerge] = useState(snapshot.settings.merge_window_seconds)
  const mutedUntil = snapshot.settings.muted_until ?? null
  const [now] = useState(() => Date.now())
  const tempMuted = mutedUntil !== null && mutedUntil > now
  const setTempMute = (until: number | null, message: string) => {
    void saveSettings({ muted: false, muted_until: until }, message)
  }
  const endOfTodayMs = () => {
    const next = new Date()
    next.setHours(24, 0, 0, 0)
    return next.getTime()
  }
  return (
    <>
      <h2 className="section-heading">{t("打扰规则")}</h2>
      <p className="section-description">
        {t("暂缓播报时仍会接收消息。紧急消息也遵守这些规则。")}
      </p>
      <Preference
        label={t("静音")}
        description={t("立即停止声音，保留未完成消息。")}
        checked={snapshot.settings.muted}
        onChange={(muted) => {
          void perform("mute", () => api.setMuted(muted))
        }}
        disabled={pending.has("mute")}
      />
      <div className="mt-2 mb-4 flex flex-wrap items-center gap-2">
        <span className="form-hint">{t("临时静音")}</span>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={pending.has("settings")}
          onClick={() =>
            setTempMute(Date.now() + 30 * 60_000, t("已临时静音 30 分钟"))
          }
        >
          {t("30 分钟")}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={pending.has("settings")}
          onClick={() =>
            setTempMute(Date.now() + 60 * 60_000, t("已临时静音 1 小时"))
          }
        >
          {t("1 小时")}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={pending.has("settings")}
          onClick={() => setTempMute(endOfTodayMs(), t("已临时静音至今天结束"))}
        >
          {t("直到今天结束")}
        </Button>
        {tempMuted && mutedUntil && (
          <>
            <span className="form-hint">
              {t("暂缓至 {0}", [
                new Date(mutedUntil).toLocaleTimeString(appLocale(), {
                  hour: "2-digit",
                  minute: "2-digit",
                }),
              ])}
            </span>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              disabled={pending.has("settings")}
              onClick={() => setTempMute(null, t("已取消临时静音"))}
            >
              {t("取消临时静音")}
            </Button>
          </>
        )}
      </div>
      <Preference
        label={t("会议期间暂缓播报")}
        description={t("检测到麦克风使用时暂缓播报；也可手动静音。")}
        checked={snapshot.settings.pause_during_meetings}
        onChange={(value) => {
          void saveSettings({ pause_during_meetings: value })
        }}
        disabled={pending.has("settings")}
      />
      <Preference
        label={t("摄像头被其他应用占用时暂缓播报")}
        description={t("闭麦听会或视频通话时自动暂缓，避免突然出声。")}
        checked={snapshot.settings.pause_during_camera ?? true}
        onChange={(value) => {
          void saveSettings({ pause_during_camera: value })
        }}
        disabled={pending.has("settings")}
      />
      {snapshot.capabilities?.platform === "macos" && (
        <Preference
          label={t("跟随系统专注模式")}
          description={
            snapshot.presence.focus_status === "permission_required"
              ? t("读取系统专注状态需要完全磁盘访问权限；当前未授权时不拦截。")
              : t("系统开启勿扰或专注模式时暂缓自动播报。")
          }
          checked={snapshot.settings.respect_system_focus ?? false}
          onChange={(value) => {
            void saveSettings({ respect_system_focus: value })
          }}
          disabled={pending.has("settings")}
        />
      )}
      <Preference
        label={t("定时勿扰")}
        description={t("使用本机时间，可跨越午夜。")}
        checked={snapshot.settings.quiet_schedule_enabled}
        onChange={(value) => {
          void saveSettings({ quiet_schedule_enabled: value })
        }}
        disabled={pending.has("settings")}
      />
      <form
        className="mt-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings(
            {
              quiet_start: start,
              quiet_end: end,
            },
            t("勿扰时段已保存")
          )
        }}
      >
        <FieldGroup>
          <div className="form-columns">
            <TextField
              label={t("勿扰开始")}
              type="time"
              value={start}
              onChange={(event) => setStart(event.target.value)}
              required
            />
            <TextField
              label={t("勿扰结束")}
              type="time"
              value={end}
              onChange={(event) => setEnd(event.target.value)}
              required
            />
          </div>
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("settings")}>
            {t("保存勿扰时段")}
          </BusyButton>
        </div>
      </form>
      <form
        className="mt-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings({ merge_window_seconds: merge })
        }}
      >
        <FieldGroup>
          <NumberField
            label={t("普通消息合并等待（秒）")}

            min={0}
            max={60}
            value={merge}
            onValueChange={(value) => setMerge(value)}
            required
            description={t(
              "同一来源、同一会话的普通消息会合并。紧急消息和直接播报不等待。"
            )}
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("settings")}>
            {t("保存合并等待时间")}
          </BusyButton>
        </div>
      </form>
    </>
  )
}
