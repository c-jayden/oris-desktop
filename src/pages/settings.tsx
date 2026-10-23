import { AppLanguageSettings } from "@/components/oris/app-language-settings"
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Settings forms send small changes to Rust. Secret values are handled separately.
import { useEffect, useRef, useState } from "react"
import { Camera, Fingerprint, LockKeyhole, Trash2 } from "lucide-react"
import { api, type PresenceAction } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { usePermissions } from "@/lib/permissions"
import { CameraPanel } from "@/components/oris/camera-panel"
import { PermissionList } from "@/components/oris/permission-gate"
import { presenceLabels } from "@/lib/presentation"
import { VoiceSettings } from "@/components/oris/voice-settings"
import { ShortcutSettings } from "@/components/oris/shortcut-settings"
import { HistoryLockSettings } from "@/components/oris/history-lock-settings"
import { useTheme } from "@/components/theme-provider"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import { FieldGroup } from "@/components/ui/field"
import { Separator } from "@/components/ui/separator"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import {
  BusyButton,
  ChoiceField,
  Preference,
  TextField,
  NumberField,
} from "@/components/oris/form-controls"

const sections = [
  {
    id: "general",
    get label() {
      return t("通用")
    },
  },
  {
    id: "voice",
    get label() {
      return t("声音")
    },
  },
  {
    id: "presence",
    get label() {
      return t("播报与在场")
    },
  },
  {
    id: "quiet",
    get label() {
      return t("打扰规则")
    },
  },
  {
    id: "summary",
    get label() {
      return t("AI 摘要")
    },
  },
  {
    id: "privacy",
    get label() {
      return t("访问与数据")
    },
  },
]

// Show where a secret comes from without loading its saved value into the form.
function SecretField({
  name,
  value,
  onChange,
}: {
  name: "minimax" | "summary"
  value: string
  onChange: (value: string) => void
}) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const configured = snapshot.secret_status[name]
  const origin = snapshot.secret_origins?.[name]
  return (
    <div className="flex flex-col gap-3">
      <TextField
        label="API Key"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        disabled={origin === "env" || origin === "process_env"}
        type="password"
        autoComplete="new-password"
        placeholder={
          origin === "unavailable" || origin === "legacy_pending"
            ? t("已保存的密钥暂不可读，请恢复访问")
            : configured
              ? t("已配置，留空保留现有密钥")
              : t("粘贴 API Key")
        }
        description={
          origin === "env" || origin === "process_env"
            ? t("由外部配置管理，请修改配置后重启。")
            : undefined
        }
      />
      {(origin === "unavailable" || origin === "legacy_pending") && (
        <div className="flex flex-wrap items-center gap-2">
          <span className="form-hint">
            {t("现有密钥暂不可读，无需重新填写。")}
          </span>
          <BusyButton
            type="button"
            variant="outline"
            size="sm"
            busy={pending.has(`secret:${name}`)}
            onClick={() =>
              void perform(
                `secret:${name}`,
                () => api.authorizeSecret(name),
                snapshot.configuration
                  ? t("旧密钥已迁移")
                  : t("系统凭据库访问已恢复")
              )
            }
          >
            {snapshot.configuration ? t("迁移旧密钥") : t("恢复系统凭据库访问")}
          </BusyButton>
        </div>
      )}
    </div>
  )
}

// Configure the AI used for summaries separately from the speech service.
function SummarySettings() {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const [settings, setSettings] = useState(snapshot.settings.summary)
  const [draftRevision, setDraftRevision] = useState(snapshot.settings_revision)
  const [secret, setSecret] = useState("")
  const secretRevision = useRef(snapshot.secret_revisions?.summary ?? 0)
  return (
    <section
      id="summary-settings-target"
      className="connection-settings-target"
      tabIndex={-1}
      aria-label={t("AI摘要设置")}
    >
      <h2 className="section-heading">{t("先整理，再告诉你")}</h2>
      <p className="section-description">{t("连接兼容 OpenAI 的服务。")}</p>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          void perform(
            "summary-save",
            async () => {
              await (draftRevision === undefined
                ? api.settings({ summary: settings })
                : api.settings({ summary: settings }, draftRevision))
              setDraftRevision((revision) =>
                revision === undefined ? revision : revision + 1
              )
              if (secret.trim()) {
                const expected = secretRevision.current
                const result = await api.secret("summary", secret, expected)
                if (result && secretRevision.current === expected)
                  secretRevision.current = result.revision
              }
            },
            t("摘要设置已保存")
          ).then((ok) => {
            if (ok) setSecret("")
          })
        }}
      >
        <FieldGroup>
          <TextField
            label={t("服务地址")}
            value={settings.base_url}
            onChange={(event) =>
              setSettings({ ...settings, base_url: event.target.value })
            }
            type="url"
            required
            spellCheck={false}
            description={t("通常以 /v1 结尾。")}
          />
          <TextField
            label={t("模型")}
            value={settings.model}
            onChange={(event) =>
              setSettings({ ...settings, model: event.target.value })
            }
            placeholder={t("填写服务商提供的模型 ID")}
            required
            spellCheck={false}
          />
          <SecretField
            name="summary"
            value={secret}
            onChange={(value) => {
              if (!secret)
                secretRevision.current = Math.max(
                  secretRevision.current,
                  snapshot.secret_revisions?.summary ?? 0
                )
              setSecret(value)
            }}
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("summary-save")}>
            {t("保存设置")}
          </BusyButton>
          <BusyButton
            type="button"
            variant="outline"
            busy={pending.has("test-summary")}
            tooltip={t("测试已保存的配置")}
            disabled={
              !snapshot.secret_status.summary ||
              !snapshot.settings.summary.model
            }
            onClick={() => {
              void perform(
                "test-summary",
                () => api.test("summary"),
                t("配置测试成功")
              )
            }}
          >
            {t("测试配置")}
          </BusyButton>
        </div>
      </form>
      <Separator className="form-separator" />
      <Alert>
        <LockKeyhole />
        <AlertTitle>{t("AI 数据使用")}</AlertTitle>
        <AlertDescription>
          {t(
            "启用的消息摘要、邮件分类和服务短信识别会发送到此服务。识别失败时，验证码不会自动复制。"
          )}
        </AlertDescription>
      </Alert>
    </section>
  )
}

// Choose a speaking mode and share one idle timer between activity and camera assistance.
function PresenceSettings() {
  useLanguage()

  const { snapshot, perform, pending, confirm, saveSettings } = useWorkspace()
  const { report } = usePermissions()
  const [idle, setIdle] = useState(snapshot.settings.idle_seconds)
  const idleWrites = useRef(Promise.resolve())
  const presence = snapshot.presence
  const cameraAvailable = snapshot.capabilities?.camera_assist !== false
  const cameraEnabled = snapshot.settings.camera_assist_enabled
  const cameraPermission = report?.camera ?? presence.camera_permission
  const cameraCanUse =
    cameraPermission === "authorized" ||
    (snapshot.capabilities?.platform === "windows" &&
      !["denied", "restricted", "unavailable"].includes(cameraPermission))
  const mode = !snapshot.settings.presence_enabled
    ? "manual"
    : cameraEnabled
      ? "camera"
      : "activity"
  const action = (name: PresenceAction, message: string) => {
    void perform(
      `presence:${name}`,
      async () => {
        if (name === "enroll" || name === "verify" || name === "enroll_add") {
          const result = await api.verifyIdentity(name)
          if (
            result.outcome !== "enrolled" &&
            result.outcome !== "owner" &&
            result.outcome !== "updated"
          )
            throw new Error(result.detail)
          return result
        }
        return api.presence(name)
      },
      message
    )
  }
  return (
    <>
      <h2 className="section-heading">{t("让 ORIS 知道何时开口")}</h2>
      <p className="section-description">
        {t("自动模式下，离开时暂缓播报，回来后补播。")}
      </p>
      <ChoiceField
        label={t("播报模式")}
        value={mode}
        disabled={pending.has("settings")}
        onChange={(value) =>
          void saveSettings({
            presence_enabled: value !== "manual",
            camera_assist_enabled: value === "camera",
          })
        }
        options={[
          { value: "activity", label: t("键鼠活动 · 自动播报") },
          ...(cameraAvailable || cameraEnabled
            ? [{ value: "camera", label: t("摄像头辅助 · 自动播报") }]
            : []),
          { value: "manual", label: t("手动播报") },
        ]}
        description={t(
          "根据键鼠活动判断在场；摄像头辅助会在空闲到期时再次确认。"
        )}
      />
      <div className="mt-4">
        <NumberField
          label={t("空闲多久后视为离开（秒）")}
          value={idle}
          onValueChange={(value) => {
            setIdle(value)
            if (
              Number.isInteger(value) &&
              value >= 15 &&
              value <= 3600 &&
              value !== idle
            )
              idleWrites.current = idleWrites.current.then(async () => {
                await perform("idle-settings", () =>
                  api.settings({ idle_seconds: value })
                )
              })
          }}
          min={15}
          max={3600}
          required
          description={t("摄像头辅助可确认你仍在场。锁屏后立即停止播报。")}
        />
      </div>
      {snapshot.capabilities?.input_activity === false && (
        <Alert className="mt-4">
          <AlertDescription>
            {t("此平台暂不能读取键鼠活动，可使用手动播报。")}
          </AlertDescription>
        </Alert>
      )}
      {!cameraAvailable && (
        <Alert className="mt-4">
          <AlertDescription>
            {t("当前平台尚不支持摄像头辅助，可继续使用键鼠活动或手动播报。")}
          </AlertDescription>
        </Alert>
      )}
      {cameraAvailable &&
        (cameraEnabled ||
          presence.enrolled ||
          presence.identity_storage_error) && (
          <>
            <Separator className="form-separator" />
            <h3 className="section-heading">{t("摄像头辅助与本人身份")}</h3>
            <CameraPanel
              deviceId={snapshot.settings.camera_device_id || "default"}
              authorized={cameraCanUse}
              busy={
                pending.has("presence:enroll") ||
                pending.has("presence:verify") ||
                pending.has("presence:enroll_add")
              }
              onDeviceChange={(id) => saveSettings({ camera_device_id: id })}
            />
            <div className="mb-4 flex flex-wrap items-center gap-2">
              <Badge variant="secondary">
                {presenceLabels[presence.state] || presence.state}
              </Badge>
              <Badge variant="outline">
                {presence.identity_storage_error
                  ? t("身份档案暂不可读")
                  : presence.enrolled
                    ? t("已录入本人身份 · {0} 组角度", [
                        presence.identity_samples ?? 1,
                      ])
                    : t("尚未录入身份")}
              </Badge>
            </div>
            <Alert>
              <Fingerprint />
              <AlertTitle>
                {presence.identity_storage_error
                  ? t("需要恢复身份档案访问")
                  : systemText(presence.reason) || t("等待身份核验")}
              </AlertTitle>
              <AlertDescription>
                {presence.identity_valid
                  ? t("已确认你仍在电脑前。")
                  : t("在本机识别，不保存照片；人脸特征仅保存在本机。")}
              </AlertDescription>
            </Alert>
            <div className="form-footer">
              {!cameraCanUse && (
                <BusyButton
                  variant="outline"
                  busy={pending.has("presence:request_camera")}
                  onClick={() =>
                    action(
                      cameraPermission === "denied" ||
                        cameraPermission === "restricted"
                        ? "open_camera_settings"
                        : "request_camera",
                      cameraPermission === "denied" ||
                        cameraPermission === "restricted"
                        ? t("请在系统设置中允许摄像头访问。")
                        : t("请允许摄像头访问。")
                    )
                  }
                >
                  <Camera data-icon="inline-start" />
                  {t("允许使用摄像头")}
                </BusyButton>
              )}
              {presence.identity_storage_error && (
                <BusyButton
                  variant="outline"
                  busy={pending.has("presence:unlock_identity")}
                  onClick={() => action("unlock_identity", t("档案访问已恢复"))}
                >
                  {t("恢复身份档案访问")}
                </BusyButton>
              )}
              {!presence.enrolled && !presence.identity_storage_error && (
                <BusyButton
                  disabled={!cameraCanUse || pending.has("presence:verify")}
                  busy={pending.has("presence:enroll")}
                  onClick={() => action("enroll", t("本人身份已成功录入"))}
                >
                  <Camera data-icon="inline-start" />
                  {t("录入本人身份")}
                </BusyButton>
              )}
              <BusyButton
                variant={presence.enrolled ? "default" : "outline"}
                disabled={
                  !presence.enrolled ||
                  Boolean(presence.identity_storage_error) ||
                  !cameraCanUse ||
                  pending.has("presence:enroll") ||
                  pending.has("presence:enroll_add")
                }
                busy={pending.has("presence:verify")}
                onClick={() => action("verify", t("本人身份核验通过"))}
              >
                {t("立即核验")}
              </BusyButton>
              {presence.enrolled && (
                <BusyButton
                  variant="outline"
                  disabled={
                    !cameraCanUse ||
                    (presence.identity_samples ?? 1) >= 5 ||
                    pending.has("presence:verify")
                  }
                  busy={pending.has("presence:enroll_add")}
                  onClick={() => action("enroll_add", t("当前角度样本已补充"))}
                >
                  {t("补充当前角度")}
                </BusyButton>
              )}
              {presence.enrolled && (
                <Button
                  variant="destructive"
                  onClick={() =>
                    confirm({
                      title: t("移除本人身份？"),
                      description: t(
                        "本机的人脸特征将被删除。之后可改用键鼠模式，或重新录入本人身份。"
                      ),
                      label: t("移除身份"),
                      destructive: true,
                      onConfirm: () => api.presence("forget").then(() => {}),
                    })
                  }
                >
                  {t("移除身份")}
                </Button>
              )}
            </div>
            {presence.enrolled && (
              <p className="form-hint mt-3">
                {t("每次保持一个角度，最多 5 组。更换本人需先移除现有身份。")}
              </p>
            )}
            {(pending.has("presence:enroll") ||
              pending.has("presence:verify") ||
              pending.has("presence:enroll_add")) && (
              <p className="form-hint mt-3" role="status">
                {t("请保持不动，确保完整面部入镜。")}
              </p>
            )}
          </>
        )}
    </>
  )
}

// Control when automatic speech should wait, including meeting protection.
function QuietSettings() {
  useLanguage()

  const { snapshot, pending, saveSettings, perform } = useWorkspace()
  const [start, setStart] = useState(snapshot.settings.quiet_start)
  const [end, setEnd] = useState(snapshot.settings.quiet_end)
  const [merge, setMerge] = useState(snapshot.settings.merge_window_seconds)
  return (
    <>
      <h2 className="section-heading">{t("让提醒有分寸")}</h2>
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
              merge_window_seconds: merge,
            },
            t("播报安排已保存")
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
            {t("保存打扰规则")}
          </BusyButton>
        </div>
      </form>
    </>
  )
}

function GeneralSettings() {
  useLanguage()

  const { snapshot, pending, saveSettings } = useWorkspace()
  const { theme, setTheme } = useTheme()
  const [salutation, setSalutation] = useState(
    snapshot.settings.salutation ?? "先生"
  )
  const [host, setHost] = useState(snapshot.settings.server.host)
  const [port, setPort] = useState(snapshot.settings.server.port)
  return (
    <>
      <h2 className="section-heading">{t("通用设置")}</h2>
      <AppLanguageSettings />
      <p className="section-description">
        {t("关闭窗口后，ORIS 仍会接收和播报消息。")}
      </p>
      <form
        className="mb-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings({ salutation: salutation.trim() }, t("称呼已保存"))
        }}
      >
        <TextField
          label={t("称呼")}
          value={salutation}
          onChange={(event) => setSalutation(event.target.value)}
          maxLength={40}
          placeholder={t("例如：先生")}
          description={t("用于问候语，留空不添加称呼。")}
          action={
            <BusyButton type="submit" busy={pending.has("settings")}>
              {t("保存称呼")}
            </BusyButton>
          }
        />
      </form>
      <FieldGroup>
        <ChoiceField
          label={t("外观")}
          value={theme}
          onChange={(value) => {
            const next = value as "light" | "dark" | "system"
            if (!snapshot.configuration) setTheme(next)
            else void saveSettings({ theme: next })
          }}
          options={[
            { value: "system", label: t("跟随系统") },
            { value: "light", label: t("浅色") },
            { value: "dark", label: t("深色") },
          ]}
        />
      </FieldGroup>
      <div className="mt-4">
        <Preference
          label={t("登录时启动")}
          checked={snapshot.settings.autostart}
          onChange={(value) => {
            void saveSettings({ autostart: value })
          }}
          disabled={pending.has("settings")}
        />
      </div>
      <Separator className="form-separator" />
      <div
        id="connection-settings-target"
        className="connection-settings-target"
        tabIndex={-1}
        aria-label={t("连接设置")}
      >
        <h3 className="section-heading">{t("连接设置")}</h3>
        <Preference
          label={t("允许外部请求接入")}
          description={t("每个来源使用独立令牌，可在“接入”中管理。")}
          checked={snapshot.settings.server.enabled}
          onChange={(value) => {
            void saveSettings({ server: { enabled: value } })
          }}
          disabled={pending.has("settings")}
        />
        <form
          className="mt-4"
          onSubmit={(event) => {
            event.preventDefault()
            void saveSettings({ server: { host, port } }, t("连接设置已保存"))
          }}
        >
          <FieldGroup>
            <ChoiceField
              label={t("监听范围")}
              value={host}
              onChange={setHost}
              options={[
                { value: "127.0.0.1", label: t("仅这台电脑（127.0.0.1）") },
                { value: "0.0.0.0", label: t("允许局域网（0.0.0.0）") },
              ]}
            />
            <NumberField
              label={t("端口")}
              value={port}
              onValueChange={(value) => setPort(value)}

              min={1024}
              max={65535}
              required
            />
          </FieldGroup>
          <div className="form-footer">
            <BusyButton type="submit" busy={pending.has("settings")}>
              {t("保存接口设置")}
            </BusyButton>
          </div>
        </form>
        <Separator className="form-separator" />
      </div>
      <ShortcutSettings />
      <Separator className="form-separator" />
      <Button
        variant="outline"
        onClick={() => {
          void saveSettings(
            { onboarding_completed: false },
            t("首次引导已恢复，回到待播消息继续")
          )
        }}
      >
        {t("重新显示首次引导")}
      </Button>
    </>
  )
}

// Show live permission checks and controls for stored app data.
function PrivacySettings() {
  useLanguage()

  const { snapshot, pending, confirm, saveSettings, perform } = useWorkspace()
  const { error } = usePermissions()
  const [days, setDays] = useState(snapshot.settings.retention_days)
  return (
    <>
      <div className="flex items-center justify-between gap-3">
        <h2 className="section-heading">{t("访问与数据")}</h2>
      </div>
      <p className="section-description">
        {t("只需授权你使用的功能；其他功能仍可使用。")}
      </p>
      {error && (
        <Alert variant="destructive" className="mb-4">
          <AlertDescription>{systemText(error)}</AlertDescription>
        </Alert>
      )}
      <PermissionList
        platform={
          typeof snapshot.capabilities?.platform === "string"
            ? snapshot.capabilities.platform
            : undefined
        }
      />
      <Separator className="form-separator" />
      <HistoryLockSettings />
      <Separator className="form-separator" />
      {snapshot.configuration && (
        <>
          <h3 className="section-heading">{t("配置与诊断文件")}</h3>
          <div className="form-footer">
            <Button
              variant="outline"
              onClick={() => void perform("open-config", api.openConfig)}
            >
              {t("打开配置目录")}
            </Button>
            <Button
              variant="outline"
              onClick={() => void perform("open-logs", api.openLogs)}
            >
              {t("打开日志目录")}
            </Button>
          </div>
          <Separator className="form-separator" />
        </>
      )}
      <h3 className="section-heading">{t("本地消息保留")}</h3>
      <form
        className="mt-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings({ retention_days: days }, t("保留天数已保存"))
        }}
      >
        <FieldGroup>
          <ChoiceField
            label={t("保留天数")}
            value={String(days)}
            onChange={(value) => setDays(Number(value))}
            options={[
              ...[1, 3, 7, 14, 30, 180].map((value) => ({
                value: String(value),
                label: t("{0} 天", [value]),
              })),
              { value: "0", label: t("不限") },
              ...(![0, 1, 3, 7, 14, 30, 180].includes(days)
                ? [
                    {
                      value: String(days),
                      label: t("{0} 天（当前设置）", [days]),
                    },
                  ]
                : []),
            ]}
            description={
              days === 0
                ? t("不自动清理消息记录。")
                : t("定期清理超期记录；未完成和已归档的播报记录保留。")
            }
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("settings")}>
            {t("保存保留期限")}
          </BusyButton>
          <Button
            variant="destructive"
            type="button"
            onClick={() =>
              confirm({
                title: t("清空本地消息与播报记录？"),
                description: t(
                  "删除本地原文、摘要和播报记录；保留配置、凭据、本人身份及邮件去重标识。此操作无法撤销。"
                ),
                label: t("清空消息记录"),
                destructive: true,
                onConfirm: () => api.clearHistory(),
              })
            }
          >
            <Trash2 data-icon="inline-start" />
            {t("清空消息记录")}
          </Button>
        </div>
      </form>
    </>
  )
}

export function SettingsPage({
  onReturnToReview,
  initialSection = "general",
  onSectionChange,
}: {
  onReturnToReview?: () => void
  initialSection?: string
  onSectionChange?: () => void
}) {
  useLanguage()

  const { pending: settingsPending } = useWorkspace()
  const [section, setSection] = useState(
    initialSection === "connection"
      ? "general"
      : initialSection === "summary-review"
        ? "summary"
        : initialSection
  )
  const connectionJumpUsed = useRef(false)
  useEffect(() => {
    const targetId =
      initialSection === "connection" && section === "general"
        ? "connection-settings-target"
        : initialSection === "summary-review" && section === "summary"
          ? "summary-settings-target"
          : null
    if (!targetId || connectionJumpUsed.current) return
    const target = document.getElementById(targetId)
    const frame = requestAnimationFrame(() => {
      connectionJumpUsed.current = true
      const scroller = target?.closest<HTMLElement>(".settings-content")
      if (target && scroller) {
        const rect = target.getBoundingClientRect(),
          viewport = scroller.getBoundingClientRect()
        scroller.scrollTo({
          top:
            scroller.scrollTop +
            rect.top -
            viewport.top -
            Math.max(16, (viewport.height - rect.height) / 2),
          behavior: "auto",
        })
      }
      if (document.activeElement === document.body)
        target?.focus({ preventScroll: true })
      target?.setAttribute("data-highlight", "true")
    })
    const timer = setTimeout(
      () => target?.removeAttribute("data-highlight"),
      1600
    )
    return () => {
      cancelAnimationFrame(frame)
      clearTimeout(timer)
      target?.removeAttribute("data-highlight")
    }
  }, [initialSection, section])

  const content =
    section === "voice" ? (
      <VoiceSettings />
    ) : section === "summary" ? (
      <SummarySettings />
    ) : section === "presence" ? (
      <PresenceSettings />
    ) : section === "quiet" ? (
      <QuietSettings />
    ) : section === "general" ? (
      <GeneralSettings />
    ) : (
      <PrivacySettings />
    )
  return (
    <div className="settings-layout">
      <nav className="settings-nav" aria-label={t("设置分类")}>
        {sections.map((item) => (
          <button
            key={item.id}
            aria-current={section === item.id ? "page" : undefined}
            onClick={() => {
              if (item.id !== section) {
                onSectionChange?.()
                setSection(item.id)
              }
            }}
          >
            {item.label}
          </button>
        ))}
      </nav>
      <div
        className="settings-content"
        key={section}
        role="region"
        aria-label={t("设置内容")}
        tabIndex={0}
      >
        {onReturnToReview && initialSection === "summary-review" && (
          <Button
            variant="outline"
            className="mb-4"
            disabled={settingsPending.has("summary-save")}
            onClick={onReturnToReview}
          >
            {t("返回邮件回顾")}
          </Button>
        )}
        {content}
      </div>
    </div>
  )
}
