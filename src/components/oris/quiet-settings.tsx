import { appLocale, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Configure mute, temporary mute, meeting protection, quiet hours and the ordinary-message merge delay.
import {
  BusyButton,
  ChoiceField,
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
  const platform = snapshot.capabilities?.platform
  const [start, setStart] = useState(snapshot.settings.quiet_start)
  const [end, setEnd] = useState(snapshot.settings.quiet_end)
  const [merge, setMerge] = useState(snapshot.settings.merge_window_seconds)
  const [icsUrl, setIcsUrl] = useState("")
  const icsConfigured = Boolean(snapshot.secret_status.calendar_ics)
  const icsHost = snapshot.calendar_ics_host ?? null
  const icsProcessControlled =
    snapshot.secret_origins?.calendar_ics === "process_env"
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
      {(platform === "macos" || platform === "windows") && (
        <Preference
          label={t("跟随系统专注模式")}
          description={
            platform === "windows"
              ? t("系统开启专注助手或全屏勿扰时暂缓自动播报。")
              : snapshot.presence.focus_status === "permission_required"
                ? t(
                    "读取系统专注状态需要完全磁盘访问权限；当前未授权时不拦截。"
                  )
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
        label={
          platform === "macos"
            ? t("只读系统日历（会前提醒与会议防打扰）")
            : t("只读日历订阅（会前提醒与会议防打扰）")
        }
        description={t(
          "仅只读今日日程的标题与起止时间，不修改日历，也不读取参会人与备注。"
        )}
        checked={snapshot.settings.calendar_enabled ?? false}
        onChange={(value) => {
          void saveSettings({ calendar_enabled: value })
        }}
        disabled={pending.has("settings")}
      />
      {snapshot.settings.calendar_enabled && (
        <div className="mb-4 flex flex-col gap-3 rounded-lg border border-border/70 p-3">
          {platform === "macos" &&
            snapshot.presence.calendar_status !== "authorized" && (
              <div className="flex flex-wrap items-center justify-between gap-2">
                <span className="form-hint">
                  {snapshot.presence.calendar_status === "denied" ||
                  snapshot.presence.calendar_status === "restricted"
                    ? t("尚未获得日历读取权限，请在系统设置中允许访问。")
                    : t("授权 ORIS 只读系统日历后即可生效。")}
                </span>
                <div className="flex items-center gap-2">
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    onClick={() =>
                      void perform("calendar-auth", () =>
                        api.presence("request_calendar")
                      )
                    }
                  >
                    {t("请求日历权限")}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    onClick={() =>
                      void perform("calendar-settings", () =>
                        api.presence("open_calendar_settings")
                      )
                    }
                  >
                    {t("打开系统设置")}
                  </Button>
                </div>
              </div>
            )}
          <form
            onSubmit={(event) => {
              event.preventDefault()
              const trimmed = icsUrl.trim()
              if (!trimmed) return
              void perform(
                "calendar-ics",
                async () => {
                  await api.secret(
                    "calendar_ics",
                    trimmed,
                    snapshot.secret_revisions?.calendar_ics
                  )
                  setIcsUrl("")
                },
                t("日历订阅已保存")
              )
            }}
          >
            <FieldGroup>
              <TextField
                label={
                  platform === "macos"
                    ? t("附加 ICS 日历订阅链接（选填）")
                    : t("ICS 日历订阅链接（只读）")
                }
                type="password"
                inputMode="url"
                autoComplete="off"
                value={icsUrl}
                disabled={icsProcessControlled || pending.has("calendar-ics")}
                onChange={(event) => setIcsUrl(event.target.value)}
                placeholder={
                  icsConfigured
                    ? icsHost
                      ? t("已配置（{0}），输入新链接以替换", [icsHost])
                      : t("已配置订阅链接，输入新链接以替换")
                    : "https://... / webcal://..."
                }
                description={
                  icsProcessControlled
                    ? t("此日历订阅链接由环境变量 ORIS_CALENDAR_ICS_URL 提供。")
                    : snapshot.presence.calendar_status === "error"
                      ? t(
                          "日历订阅读取失败，请检查网络或确认链接为有效的 https:// / webcal:// 直连 ICS 地址。"
                        )
                      : t(
                          "支持 Outlook / Google Calendar / 飞书 / 钉钉 / iCloud 导出的只读 .ics 订阅链接；完整地址存入本地凭据库，界面仅展示主机名。"
                        )
                }
              />
            </FieldGroup>
            <div className="form-footer flex flex-wrap items-center gap-2">
              <BusyButton
                type="submit"
                busy={pending.has("calendar-ics")}
                disabled={icsProcessControlled || !icsUrl.trim()}
              >
                {t("保存日历订阅")}
              </BusyButton>
              {icsConfigured && !icsProcessControlled && (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  disabled={pending.has("calendar-ics")}
                  onClick={() =>
                    void perform(
                      "calendar-ics",
                      async () => {
                        await api.removeSecret(
                          "calendar_ics",
                          snapshot.secret_revisions?.calendar_ics ?? 0
                        )
                        setIcsUrl("")
                      },
                      t("日历订阅已清除")
                    )
                  }
                >
                  {t("清除订阅")}
                </Button>
              )}
            </div>
          </form>
          <Preference
            label={t("日历日程进行中暂缓播报")}
            description={t("非全天日程进行期间自动进入会议保护。")}
            checked={snapshot.settings.calendar_meeting_guard ?? true}
            onChange={(value) => {
              void saveSettings({ calendar_meeting_guard: value })
            }}
            disabled={pending.has("settings")}
          />
          <ChoiceField
            label={t("会前语音提醒")}
            value={String(snapshot.settings.calendar_pre_meeting_minutes ?? 5)}
            onChange={(value) => {
              void saveSettings({
                calendar_pre_meeting_minutes: Number(value),
              })
            }}
            disabled={pending.has("settings")}
            options={[
              { value: "0", label: t("关闭") },
              { value: "5", label: t("提前 5 分钟") },
              { value: "10", label: t("提前 10 分钟") },
              { value: "15", label: t("提前 15 分钟") },
            ]}
          />
        </div>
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
