// Settings forms send small changes to Rust. Secret values are handled separately.
import { useEffect, useRef, useState } from "react"
import {
  Camera,
  Fingerprint,
  LockKeyhole,
  Trash2,
} from "lucide-react"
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
import {
  FieldGroup,
} from "@/components/ui/field"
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
  { id: "general", label: "通用" },
  { id: "voice", label: "声音" },
  { id: "presence", label: "播报与在场" },
  { id: "quiet", label: "打扰规则" },
  { id: "summary", label: "AI 摘要" },
  { id: "privacy", label: "访问与数据" },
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
          (origin === "unavailable" || origin === "legacy_pending")
            ? "已保存的密钥暂不可读，请恢复访问"
            : configured
              ? "已配置，留空保留现有密钥"
              : "粘贴 API Key"
        }
        description={
          origin === "env" || origin === "process_env"
            ? "由外部配置管理，请修改配置后重启。"
            : undefined
        }
      />
      {(origin === "unavailable" || origin === "legacy_pending") && (
        <div className="flex flex-wrap items-center gap-2">
          <span className="form-hint">现有密钥暂不可读，无需重新填写。</span>
          <BusyButton
            type="button"
            variant="outline"
            size="sm"
            busy={pending.has(`secret:${name}`)}
            onClick={() =>
              void perform(
                `secret:${name}`,
                () => api.authorizeSecret(name),
                snapshot.configuration ? "旧密钥已迁移" : "系统凭据库访问已恢复"
              )
            }
          >
            {snapshot.configuration ? "迁移旧密钥" : "恢复系统凭据库访问"}
          </BusyButton>
        </div>
      )}

    </div>
  )
}

// Configure the AI used for summaries separately from the speech service.
function SummarySettings() {
  const { snapshot, perform, pending } = useWorkspace()
  const [settings, setSettings] = useState(snapshot.settings.summary)
  const [secret, setSecret] = useState("")
  return (
    <section id="summary-settings-target" className="connection-settings-target" tabIndex={-1} aria-label="AI摘要设置">
      <h2 className="section-heading">先整理，再告诉你</h2>
      <p className="section-description">
        连接兼容 OpenAI 的服务。
      </p>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          void perform(
            "summary-save",
            async () => {
              await api.settings({ summary: settings })
              if (secret.trim()) await api.secret("summary", secret)
            },
            "摘要设置已保存"
          ).then((ok) => {
            if (ok) setSecret("")
          })
        }}
      >
        <FieldGroup>
          <TextField
            label="服务地址"
            value={settings.base_url}
            onChange={(event) =>
              setSettings({ ...settings, base_url: event.target.value })
            }
            type="url"
            required
            spellCheck={false}
            description="通常以 /v1 结尾。"
          />
          <TextField
            label="模型"
            value={settings.model}
            onChange={(event) =>
              setSettings({ ...settings, model: event.target.value })
            }
            placeholder="填写服务商提供的模型 ID"
            required
            spellCheck={false}
          />
          <SecretField name="summary" value={secret} onChange={setSecret} />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("summary-save")}>
            保存设置
          </BusyButton>
          <BusyButton
            type="button"
            variant="outline"
            busy={pending.has("test-summary")}
            tooltip="测试已保存的配置"
            disabled={
              !snapshot.secret_status.summary ||
              !snapshot.settings.summary.model
            }
            onClick={() => {
              void perform(
                "test-summary",
                () => api.test("summary"),
                "配置测试成功"
              )
            }}
          >
            测试配置
          </BusyButton>
        </div>
      </form>
      <Separator className="form-separator" />
      <Alert>
        <LockKeyhole />
        <AlertTitle>AI 数据使用</AlertTitle>
        <AlertDescription>
          启用的消息摘要、邮件分类和服务短信识别会发送到此服务。识别失败时，验证码不会自动复制。
        </AlertDescription>
      </Alert>
    </section>
  )
}

// Choose a speaking mode and share one idle timer between activity and camera assistance.
function PresenceSettings() {
  const { snapshot, perform, pending, confirm, saveSettings } = useWorkspace()
  const { report } = usePermissions()
  const [idle, setIdle] = useState(snapshot.settings.idle_seconds)
  const presence = snapshot.presence
  const cameraAvailable = snapshot.capabilities?.camera_assist !== false
  const cameraEnabled = snapshot.settings.camera_assist_enabled
  const cameraPermission = report?.camera ?? presence.camera_permission
  const cameraCanUse = cameraPermission === "authorized" || (
    snapshot.capabilities?.platform === "windows" &&
    !["denied", "restricted", "unavailable"].includes(cameraPermission)
  )
  const mode = !snapshot.settings.presence_enabled ? "manual" : cameraEnabled ? "camera" : "activity"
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
      <h2 className="section-heading">让 ORIS 知道何时开口</h2>
      <p className="section-description">
        自动模式下，离开时暂缓播报，回来后补播。
      </p>
      <ChoiceField label="播报模式" value={mode} disabled={pending.has("settings")} onChange={(value) => void saveSettings({ presence_enabled: value !== "manual", camera_assist_enabled: value === "camera" })} options={[
        { value: "activity", label: "键鼠活动 · 自动播报" },
        ...(cameraAvailable || cameraEnabled ? [{ value: "camera", label: "摄像头辅助 · 自动播报" }] : []),
        { value: "manual", label: "手动播报" },
      ]} description="根据键鼠活动判断在场；摄像头辅助会在空闲到期时再次确认。" />
      <form className="mt-4" onSubmit={(event) => {
        event.preventDefault()
        void saveSettings({ idle_seconds: idle }, "离开判断时间已保存")
      }}>
        <NumberField label="空闲多久后视为离开（秒）" value={idle} onValueChange={setIdle} min={15} max={3600} required description="摄像头辅助可确认你仍在场。锁屏后立即停止播报。" />
        <div className="form-footer"><BusyButton type="submit" busy={pending.has("settings")}>保存离开判断时间</BusyButton></div>
      </form>
      {snapshot.capabilities?.input_activity === false && <Alert className="mt-4"><AlertDescription>此平台暂不能读取键鼠活动，可使用手动播报。</AlertDescription></Alert>}
      {!cameraAvailable && <Alert className="mt-4"><AlertDescription>当前平台尚不支持摄像头辅助，可继续使用键鼠活动或手动播报。</AlertDescription></Alert>}
      {cameraAvailable && (cameraEnabled || presence.enrolled || presence.identity_storage_error) && <>
      <Separator className="form-separator" />
      <h3 className="section-heading">摄像头辅助与本人身份</h3>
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
            ? "身份档案暂不可读"
            : presence.enrolled
              ? `已录入本人身份 · ${presence.identity_samples ?? 1} 组角度`
              : "尚未录入身份"}
        </Badge>
      </div>
      <Alert>
        <Fingerprint />
        <AlertTitle>
          {presence.identity_storage_error
            ? "需要恢复身份档案访问"
            : presence.reason || "等待身份核验"}
        </AlertTitle>
        <AlertDescription>
          {presence.identity_valid
            ? "已确认你仍在电脑前。"
            : "在本机识别，不保存照片；人脸特征仅保存在本机。"}
        </AlertDescription>
      </Alert>
      <div className="form-footer">
        {!cameraCanUse && (
          <BusyButton
            variant="outline"
            busy={pending.has("presence:request_camera")}
            onClick={() =>
              action(
                cameraPermission === "denied" || cameraPermission === "restricted"
                  ? "open_camera_settings"
                  : "request_camera",
                cameraPermission === "denied" || cameraPermission === "restricted" ? "请在系统设置中允许摄像头访问。" : "请允许摄像头访问。"
              )
            }
          >
            <Camera data-icon="inline-start" />
            允许使用摄像头
          </BusyButton>
        )}
        {presence.identity_storage_error && (
          <BusyButton
            variant="outline"
            busy={pending.has("presence:unlock_identity")}
            onClick={() => action("unlock_identity", "档案访问已恢复")}
          >
            恢复身份档案访问
          </BusyButton>
        )}
        {!presence.enrolled && !presence.identity_storage_error && (
          <BusyButton
            disabled={
              !cameraCanUse || pending.has("presence:verify")
            }
            busy={pending.has("presence:enroll")}
            onClick={() => action("enroll", "本人身份已成功录入")}
          >
            <Camera data-icon="inline-start" />
            录入本人身份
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
          onClick={() => action("verify", "本人身份核验通过")}
        >
          立即核验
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
            onClick={() => action("enroll_add", "当前角度样本已补充")}
          >
            补充当前角度
          </BusyButton>
        )}
        {presence.enrolled && (
          <Button
            variant="destructive"
            onClick={() =>
              confirm({
                title: "移除本人身份？",
                description: "本机的人脸特征将被删除。之后可改用键鼠模式，或重新录入本人身份。",
                label: "移除身份",
                destructive: true,
                onConfirm: () => api.presence("forget").then(() => {}),
              })
            }
          >
            移除身份
          </Button>
        )}
      </div>
      {presence.enrolled && (
        <p className="form-hint mt-3">
          每次保持一个角度，最多 5 组。更换本人需先移除现有身份。
        </p>
      )}
      {(pending.has("presence:enroll") ||
        pending.has("presence:verify") ||
        pending.has("presence:enroll_add")) && (
        <p className="form-hint mt-3" role="status">
          请保持不动，确保完整面部入镜。
        </p>
      )}
      </>}
    </>
  )
}

// Control when automatic speech should wait, including meeting protection.
function QuietSettings() {
  const { snapshot, pending, saveSettings, perform } = useWorkspace()
  const [start, setStart] = useState(snapshot.settings.quiet_start)
  const [end, setEnd] = useState(snapshot.settings.quiet_end)
  const [merge, setMerge] = useState(snapshot.settings.merge_window_seconds)
  return (
    <>
      <h2 className="section-heading">让提醒有分寸</h2>
      <p className="section-description">
        暂缓播报时仍会接收消息。紧急消息也遵守这些规则。
      </p>
      <Preference label="静音" description="立即停止声音，保留未完成消息。" checked={snapshot.settings.muted} onChange={(muted) => { void perform("mute", () => api.setMuted(muted)) }} disabled={pending.has("mute")} />
      <Preference
        label="会议期间暂缓播报"
        description="检测到麦克风使用时暂缓播报；也可手动静音。"
        checked={snapshot.settings.pause_during_meetings}
        onChange={(value) => {
          void saveSettings({ pause_during_meetings: value })
        }}
        disabled={pending.has("settings")}
      />
      <Preference
        label="定时勿扰"
        description="使用本机时间，可跨越午夜。"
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
            "播报安排已保存"
          )
        }}
      >
        <FieldGroup>
          <div className="form-columns">
            <TextField
              label="勿扰开始"
              type="time"
              value={start}
              onChange={(event) => setStart(event.target.value)}
              required
            />
            <TextField
              label="勿扰结束"
              type="time"
              value={end}
              onChange={(event) => setEnd(event.target.value)}
              required
            />
          </div>
          <NumberField
            label="普通消息合并等待（秒）"

            min={0}
            max={60}
            value={merge}
            onValueChange={(value) => setMerge(value)}
            required
            description="同一来源、同一会话的普通消息会合并。紧急消息和直接播报不等待。"
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("settings")}>
            保存打扰规则
          </BusyButton>
        </div>
      </form>
    </>
  )
}

function GeneralSettings() {
  const { snapshot, pending, saveSettings } = useWorkspace()
  const { theme, setTheme } = useTheme()
  const [salutation, setSalutation] = useState(
    snapshot.settings.salutation ?? "先生"
  )
  const [host, setHost] = useState(snapshot.settings.server.host)
  const [port, setPort] = useState(snapshot.settings.server.port)
  return (
    <>
      <h2 className="section-heading">通用设置</h2>
      <p className="section-description">
        关闭窗口后，ORIS 仍会接收和播报消息。
      </p>
      <form
        className="mb-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings({ salutation: salutation.trim() }, "称呼已保存")
        }}
      >
        <TextField
          label="称呼"
          value={salutation}
          onChange={(event) => setSalutation(event.target.value)}
          maxLength={40}
          placeholder="例如：先生"
          description="用于问候语，留空不添加称呼。"
          action={<BusyButton type="submit" busy={pending.has("settings")}>保存称呼</BusyButton>}
        />
      </form>
      <FieldGroup>
        <ChoiceField
          label="外观"
          value={theme}
          onChange={(value) => {
            const next = value as "light" | "dark" | "system"
            if (!snapshot.configuration) setTheme(next)
            else void saveSettings({ theme: next })
          }}
          options={[
            { value: "system", label: "跟随系统" },
            { value: "light", label: "浅色" },
            { value: "dark", label: "深色" },
          ]}
        />
      </FieldGroup>
      <div className="mt-4">


        <Preference
          label="登录时启动"
          checked={snapshot.settings.autostart}
          onChange={(value) => {
            void saveSettings({ autostart: value })
          }}
          disabled={pending.has("settings")}
        />
      </div>
      <Separator className="form-separator" />
      <div id="connection-settings-target" className="connection-settings-target" tabIndex={-1} aria-label="连接设置">
      <h3 className="section-heading">连接设置</h3>
      <Preference
        label="允许外部请求接入"
        description="每个来源使用独立令牌，可在“接入”中管理。"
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
          void saveSettings(
            { server: { host, port } },
            "连接设置已保存"
          )
        }}
      >
        <FieldGroup>
          <ChoiceField
            label="监听范围"
            value={host}
            onChange={setHost}
            options={[
              { value: "127.0.0.1", label: "仅这台电脑（127.0.0.1）" },
              { value: "0.0.0.0", label: "允许局域网（0.0.0.0）" },
            ]}
          />
          <NumberField
            label="端口"
            value={port}
            onValueChange={(value) => setPort(value)}

            min={1024}
            max={65535}
            required
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("settings")}>
            保存接口设置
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
            "首次引导已恢复，回到待播消息继续"
          )
        }}
      >
        重新显示首次引导
      </Button>
    </>
  )
}

// Show live permission checks and controls for stored app data.
function PrivacySettings() {
  const { snapshot, pending, confirm, saveSettings, perform } = useWorkspace()
  const { error } = usePermissions()
  const [days, setDays] = useState(snapshot.settings.retention_days)
  return (
    <>
      <div className="flex items-center justify-between gap-3">
        <h2 className="section-heading">访问与数据</h2>

      </div>
      <p className="section-description">
        只需授权你使用的功能；其他功能仍可使用。
      </p>
      {error && (
        <Alert variant="destructive" className="mb-4">
          <AlertDescription>{error}</AlertDescription>
        </Alert>
      )}
      <PermissionList platform={typeof snapshot.capabilities?.platform === "string" ? snapshot.capabilities.platform : undefined} />
      <Separator className="form-separator" />
      <HistoryLockSettings />
      <Separator className="form-separator" />
      {snapshot.configuration && <>
        <h3 className="section-heading">配置与诊断文件</h3>
        <div className="form-footer">
          <Button variant="outline" onClick={() => void perform("open-config", api.openConfig)}>打开配置目录</Button>
          <Button variant="outline" onClick={() => void perform("open-logs", api.openLogs)}>打开日志目录</Button>
        </div>
        <Separator className="form-separator" />
      </>}
      <h3 className="section-heading">本地消息保留</h3>
      <form
        className="mt-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings({ retention_days: days }, "保留天数已保存")
        }}
      >
        <FieldGroup>
          <ChoiceField
            label="保留天数"
            value={String(days)}
            onChange={value => setDays(Number(value))}
            options={[
              ...[1, 3, 7, 14, 30, 180].map(value => ({ value: String(value), label: `${value} 天` })),
              { value: "0", label: "不限" },
              ...(![0, 1, 3, 7, 14, 30, 180].includes(days) ? [{ value: String(days), label: `${days} 天（当前设置）` }] : []),
            ]}
            description={days === 0 ? "不自动清理消息记录。" : "定期清理超期记录；未完成和已归档的播报记录保留。"}
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("settings")}>
            保存保留期限
          </BusyButton>
          <Button
            variant="destructive"
            type="button"
            onClick={() =>
              confirm({
                title: "清空本地消息与播报记录？",
                description:
                  "删除本地原文、摘要和播报记录；保留配置、凭据、本人身份及邮件去重标识。此操作无法撤销。",
                label: "清空消息记录",
                destructive: true,
                onConfirm: () => api.clearHistory(),
              })
            }
          >
            <Trash2 data-icon="inline-start" />
            清空消息记录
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
  onReturnToReview?: ()=>void
  initialSection?: string
  onSectionChange?: () => void
}) {
  const { pending: settingsPending } = useWorkspace()
  const [section, setSection] = useState(initialSection === "connection" ? "general" : initialSection === "summary-review" ? "summary" : initialSection)
  const connectionJumpUsed = useRef(false)
  useEffect(() => {
    const targetId=initialSection==="connection" && section==="general" ? "connection-settings-target" : initialSection==="summary-review" && section==="summary" ? "summary-settings-target" : null
    if (!targetId || connectionJumpUsed.current) return
    const target = document.getElementById(targetId)
    const frame = requestAnimationFrame(() => {
      connectionJumpUsed.current = true
      const scroller = target?.closest<HTMLElement>(".settings-content")
      if (target && scroller) {
        const rect=target.getBoundingClientRect(), viewport=scroller.getBoundingClientRect()
        scroller.scrollTo({top:scroller.scrollTop+rect.top-viewport.top-Math.max(16,(viewport.height-rect.height)/2),behavior:"auto"})
      }
      if (document.activeElement === document.body) target?.focus({preventScroll:true})
      target?.setAttribute("data-highlight","true")
    })
    const timer = setTimeout(() => target?.removeAttribute("data-highlight"),1600)
    return () => { cancelAnimationFrame(frame);clearTimeout(timer);target?.removeAttribute("data-highlight") }
  }, [initialSection,section])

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
      <nav className="settings-nav" aria-label="设置分类">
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
        aria-label="设置内容"
        tabIndex={0}
      >
        {onReturnToReview && initialSection==="summary-review" && <Button variant="outline" className="mb-4" disabled={settingsPending.has("summary-save")} onClick={onReturnToReview}>返回邮件回顾</Button>}
        {content}
      </div>
    </div>
  )
}
