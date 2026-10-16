// Settings forms send small changes to Rust. Secret values are handled separately.
import { useEffect, useRef, useState, type FormEvent } from "react"
import {
  Camera,
  Fingerprint,
  KeyRound,
  LockKeyhole,
  Speaker,
  Trash2,
} from "lucide-react"
import { api, type OutputDevice, type PresenceAction } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { usePermissions } from "@/lib/permissions"
import { SampleStatus } from "@/components/oris/sample-status"
import { CameraPanel } from "@/components/oris/camera-panel"
import { PermissionList } from "@/components/oris/permission-gate"
import { presenceLabels, sampleGreeting } from "@/lib/presentation"
import { ShortcutSettings } from "@/components/oris/shortcut-settings"
import { HistoryLockSettings } from "@/components/oris/history-lock-settings"
import { useTheme } from "@/components/theme-provider"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import {
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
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
  compact = false,
}: {
  compact?: boolean
  name: "minimax" | "summary"
  value: string
  onChange: (value: string) => void
}) {
  const { snapshot, confirm, perform, pending } = useWorkspace()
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
              : compact ? "粘贴 API Key" : "粘贴 API Key，或稍后在 .env 填写"
        }
        description={
          compact
            ? (origin === "env" || origin === "process_env" ? "密钥由外部配置管理，无法在此修改。" : configured ? "留空保留已有密钥。" : "密钥仅用于连接此服务。")
            : origin === "process_env"
            ? "由启动进程的环境变量提供；请在启动环境中修改，界面不会覆盖它。"
            : snapshot.configuration?.store === "files"
              ? "保存到 ~/.oris/.env 并立即用于后续请求；留空保留原值，界面不会显示已保存的密钥。"
            : origin === "env"
            ? "已从 .env 加载，优先于系统凭据库。请修改 .env 后重启应用；移除环境配置后才可在这里编辑。"
            : origin === "keychain" || origin === "windows_dpapi"
              ? "已安全保存在系统凭据库中，界面不会读取或显示原值。"
              : "密钥仅用于对应服务，不会出现在消息或日志中。"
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
      {!compact && (origin === "keychain" || origin === "windows_dpapi" || origin === "env_file") && (
        <Button
          type="button"
          className="self-start"
          variant="destructive"
          size="sm"
          onClick={() =>
            confirm({
              title: "移除保存的密钥？",
              description: snapshot.configuration ? "将清空应用管理的密钥；旧钥匙串条目保留，不会自动恢复。" : "将移除应用保存的密钥。",
              label: "移除密钥",
              destructive: true,
              onConfirm: () => api.removeSecret(name),
            })
          }
        >
          移除保存的密钥
        </Button>
      )}
    </div>
  )
}

// Edit MiniMax voice options and the local output device.
function VoiceSettings() {
  const { snapshot, perform, pending } = useWorkspace()
  const [speech, setSpeech] = useState(snapshot.settings.speech)
  const [pronunciation, setPronunciation] = useState(
    (snapshot.settings.speech.pronunciation_dict?.tone ?? ["ORIS/Oris"]).join(
      "\n"
    )
  )
  const [secret, setSecret] = useState("")
  const [output, setOutput] = useState(snapshot.settings.output_device)
  const [devices, setDevices] = useState<OutputDevice[]>([])
  const [deviceError, setDeviceError] = useState("")
  const sampleJob = snapshot.jobs.find(
    (job) => job.id === snapshot.onboarding?.sample_job_id
  )
  const sampleActive =
    sampleJob &&
    ![
      "completed",
      "failed",
      "cancelled",
      "skipped",
      "expired",
      "interrupted",
    ].includes(sampleJob.status)
  const [sample, setSample] = useState(
    sampleGreeting(snapshot.settings.salutation ?? "先生")
  )
  useEffect(() => {
    let active = true
    void api
      .outputDevices()
      .then((result) => {
        if (active) setDevices(result)
      })
      .catch((error) => {
        if (active) setDeviceError(String(error))
      })
    return () => {
      active = false
    }
  }, [])
  const save = async (event: FormEvent) => {
    event.preventDefault()
    const ok = await perform(
      "voice-save",
      async () => {
        await api.settings({
          speech: {
            ...speech,
            pronunciation_dict: {
              tone: pronunciation
                .split(/\r?\n/)
                .map((line) => line.trim())
                .filter(Boolean),
            },
          },
          output_device: output,
        })
        if (secret.trim()) await api.secret("minimax", secret)
      },
      "声音设置已保存"
    )
    if (ok) setSecret("")
  }
  const outputOptions = [
    { value: "default", label: "跟随系统默认设备" },
    ...devices
      .filter((device) => device.id !== "default")
      .map((device) => ({ value: device.id, label: device.name })),
  ]
  if (!outputOptions.some((option) => option.value === output))
    outputOptions.push({ value: output, label: "已选设备（当前未连接）" })
  return (
    <>
      <h2 className="section-heading">让 ORIS 用熟悉的声音说话</h2>
      <p className="section-description">
        首版使用 MiniMax。先保留温润男声，语速 1.2、声调 −1，再按听感微调。
      </p>
      <form
        onSubmit={(event) => {
          void save(event)
        }}
      >
        <FieldGroup>
          <SecretField name="minimax" value={secret} onChange={setSecret} />
          <ChoiceField
            label="音色"
            value={
              speech.voice_id === "Chinese (Mandarin)_Gentleman"
                ? speech.voice_id
                : "custom"
            }
            onChange={(value) =>
              setSpeech({
                ...speech,
                voice_id: value === "custom" ? "" : value,
              })
            }
            options={[
              { value: "Chinese (Mandarin)_Gentleman", label: "温润男声" },
              { value: "custom", label: "自定义音色" },
            ]}
          />
          {speech.voice_id !== "Chinese (Mandarin)_Gentleman" && (
            <TextField
              label="音色 ID"
              value={speech.voice_id}
              onChange={(event) =>
                setSpeech({ ...speech, voice_id: event.target.value })
              }
              required
              spellCheck={false}
              description="温润男声：Chinese (Mandarin)_Gentleman"
            />
          )}
          <details className="source-options">
            <summary>服务与模型（高级）</summary>
            <FieldGroup>
              <TextField
                label="服务地址"
                value={speech.base_url}
                onChange={(event) =>
                  setSpeech({ ...speech, base_url: event.target.value })
                }
                required
                type="url"
                spellCheck={false}
              />
              <TextField
                label="模型"
                value={speech.model}
                onChange={(event) =>
                  setSpeech({ ...speech, model: event.target.value })
                }
                required
                spellCheck={false}
              />
            </FieldGroup>
          </details>
          <div className="form-columns">
            <NumberField
              label="语速"
              value={speech.speed}
              onValueChange={(value) => setSpeech({ ...speech, speed: value })}
              min={0.5}
              max={2}
              step={0.05}
              precision={2}
              required
              description="0.5 至 2.0，1.0 为正常语速"
            />
            <NumberField
              label="声调"
              value={speech.pitch}
              onValueChange={(value) => setSpeech({ ...speech, pitch: value })}
              min={-12}
              max={12}
              step={1}
              required
              description="−12 至 12，负数更低沉"
            />
          </div>
          <div className="form-columns">
            <ChoiceField
              label="输出设备"
              value={output}
              onChange={setOutput}
              options={outputOptions}
            />
            <NumberField
              label="播放音量"
              value={speech.volume}
              onValueChange={(value) => setSpeech({ ...speech, volume: value })}
              min={0}
              max={1}
              step={0.1}
              precision={1}
              required
              description="0 为静音，1 为完整音量；也可通过系统音量调整"
            />
          </div>
          <Field>
            <FieldLabel htmlFor="pronunciation-dictionary">发音词典</FieldLabel>
            <Textarea
              id="pronunciation-dictionary"
              rows={3}
              value={pronunciation}
              onChange={(event) => setPronunciation(event.target.value)}
              spellCheck={false}
              placeholder="ORIS/Oris"
            />
            <FieldDescription>
              每行一条「原词/读法」，例如
              ORIS/Oris。保存后对所有播报生效，清空可关闭。
            </FieldDescription>
          </Field>
          {deviceError && (
            <p className="text-xs text-destructive">
              设备列表未能读取：{deviceError}
            </p>
          )}
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("voice-save")}>
            保存声音设置
          </BusyButton>
          <BusyButton
            type="button"
            variant="outline"
            busy={pending.has("test-minimax")}
            disabled={!snapshot.secret_status.minimax}
            onClick={() => {
              void perform(
                "test-minimax",
                () => api.test("minimax"),
                (result) => String(result || "MiniMax 连接测试完成")
              )
            }}
          >
            测试已保存的配置
          </BusyButton>
        </div>
      </form>
      <p className="form-hint mt-3">
        {snapshot.onboarding?.voice_tested
          ? "当前声音配置已通过连接测试。"
          : "保存后请测试连接，测试通过后即可完成声音配置。"}
      </p>
      <Separator className="form-separator" />
      <h3 className="section-heading">听一段问候</h3>
      <FieldGroup>
        <Field>
          <FieldLabel htmlFor="voice-sample">试听文本</FieldLabel>
          <Textarea
            id="voice-sample"
            value={sample}
            onChange={(event) => setSample(event.target.value)}
            rows={3}
            maxLength={2000}
          />
          <FieldDescription>
            使用已保存的配置，进入同一播报队列；自动播放仍遵守在场和勿扰规则。
          </FieldDescription>
        </Field>
      </FieldGroup>
      <div className="form-footer">
        <BusyButton
          variant="outline"
          disabled={
            !sample.trim() ||
            !snapshot.secret_status.minimax ||
            Boolean(sampleActive)
          }
          busy={pending.has("sample")}
          onClick={() => {
            void perform(
              "sample",
              () => api.sample(sample.trim()),
              "试听文本已加入播报队列"
            )
          }}
        >
          <Speaker data-icon="inline-start" />
          {sampleActive ? "试听已在队列中" : "加入试听队列"}
        </BusyButton>
      </div>
      <SampleStatus />
    </>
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
        连接兼容 OpenAI 的服务，供消息摘要、邮件分类与验证码识别使用。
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
            label="Base URL"
            value={settings.base_url}
            onChange={(event) =>
              setSettings({ ...settings, base_url: event.target.value })
            }
            type="url"
            required
            spellCheck={false}
            description="填写服务商提供的接口地址，通常以 /v1 结尾。"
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
          <SecretField compact name="summary" value={secret} onChange={setSecret} />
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
        <AlertTitle>按来源开启 AI 摘要</AlertTitle>
        <AlertDescription>
          启用摘要的消息会发送到此服务；新邮件的营销分类与验证码识别也使用此服务。失败时保留邮件，未确认的验证码不会自动复制。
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
        离开时积累消息，回来后自动补播；使用电脑期间实时播报。所有消息使用相同规则，客户端密码不阻止后台声音。
      </p>
      <ChoiceField label="播报模式" value={mode} disabled={pending.has("settings")} onChange={(value) => void saveSettings({ presence_enabled: value !== "manual", camera_assist_enabled: value === "camera" })} options={[
        { value: "activity", label: "键鼠活动 · 自动播报" },
        ...(cameraAvailable || cameraEnabled ? [{ value: "camera", label: "摄像头辅助 · 自动播报" }] : []),
        { value: "manual", label: "手动播报" },
      ]} description="键鼠模式检测到活动即可播报；摄像头辅助在空闲到期时确认你是否仍在场。" />
      <form className="mt-4" onSubmit={(event) => {
        event.preventDefault()
        void saveSettings({ idle_seconds: idle }, "离开判断时间已保存")
      }}>
        <NumberField label="键鼠无活动多久视为离开（秒）" value={idle} onValueChange={setIdle} min={15} max={3600} required description="默认 120 秒。摄像头辅助开启后，到期时核验主人；仍在场就重新计时，否则等待键鼠活动或下一次检查。系统锁屏立即停止播报。" />
        <div className="form-footer"><BusyButton type="submit" busy={pending.has("settings")}>保存离开判断时间</BusyButton></div>
      </form>
      {snapshot.capabilities?.input_activity === false && <Alert className="mt-4"><AlertDescription>此平台暂不能读取键鼠活动，可使用手动播报。</AlertDescription></Alert>}
      {!cameraAvailable && <Alert className="mt-4"><AlertDescription>当前平台尚不支持摄像头辅助，可继续使用键鼠活动或手动播报。</AlertDescription></Alert>}
      {cameraAvailable && (cameraEnabled || presence.enrolled || presence.identity_storage_error) && <>
      <Separator className="form-separator" />
      <h3 className="section-heading">摄像头辅助与本人身份</h3>
      <p className="form-hint mb-4">
        支持弱光增强与多角度样本；每次采集最多 8 帧，至少 3
        帧通过检查。上次核验耗时：
        {typeof presence.last_verification_ms === "number"
          ? `${presence.last_verification_ms} ms`
          : "尚未测量"}
        。
      </p>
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
            ? "已识别主人，可自动播报并解锁客户端。键鼠活动或成功核验会刷新在场计时。"
            : "核验在本机完成；人脸照片不会保存，特征只存放在本机。没有摄像头也可使用键鼠模式。"}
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
                "请在系统提示中允许摄像头访问，再录入身份"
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
          可分别补充轻微左转、右转、抬头或低头，每次保持一个姿势，最多保存 5
          组。
          低位摄像头可直接录入平时看屏幕的坐姿。新增样本须匹配已有身份；如需更换本人，请移除后重新录入。
        </p>
      )}
      {(pending.has("presence:enroll") ||
        pending.has("presence:verify") ||
        pending.has("presence:enroll_add")) && (
        <p className="form-hint mt-3" role="status">
          请保持当前坐姿，确保五官完整入镜，采样期间尽量不要移动。不同角度请分次补充。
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
        暂停或勿扰时继续接收消息，等合适的时候再播放。消息优先级不会绕过锁屏和打扰规则。
      </p>
      <Preference label="静音" description="立即停止声音并保留未完成消息；恢复播报后继续按现有规则运行。" checked={snapshot.settings.muted} onChange={(muted) => { void perform("mute", () => api.setMuted(muted)) }} disabled={pending.has("mute")} />
      <Preference
        label="会议期间暂缓播报"
        description="根据本机可获得的设备占用信号谨慎判断；可随时手动静音。"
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
            label="普通消息合并窗口（秒）"

            min={0}
            max={60}
            value={merge}
            onValueChange={(value) => setMerge(value)}
            required
            description="仅合并同来源、同会话的普通消息。直接说话与紧急消息不等待合并。"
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
        ORIS 在系统托盘或菜单栏运行。关闭主窗口后，接收和播报仍然继续。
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
          description="用于问候语。留空时直接问好，不添加称呼。"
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
          description="登录系统后自动启动 ORIS。"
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
        description="需要每个来源独立的访问令牌；在“接入”中管理。"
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
            "监听设置已保存并核验"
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
            description="外网域名、HTTPS 或隧道由你自行配置。"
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
        根据启用的功能申请对应权限。未授权摄像头或通知监听不会阻止进入 ORIS、接收接口消息和使用其他播报模式。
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
      <h3 className="section-heading">凭据配置</h3>
      <p className="section-description">
        {snapshot.configuration ? "普通设置保存在 config.toml，界面填写的密钥和授权码保存在 .env。进程环境优先于 .env，其次为应用配置。手动修改文件后需要重启。" : "可先在本地 .env 填写密钥与邮箱授权码；环境配置优先于系统凭据库。"}
      </p>
      <div className="flex flex-wrap gap-2">
        <Badge variant="outline">
          <KeyRound data-icon="inline-start" />
          {snapshot.diagnostics.env_loaded ? ".env 已加载" : ".env 尚未加载"}
        </Badge>
        <Badge variant="outline">
          MiniMax {snapshot.secret_status.minimax ? "已配置" : "待填写"}
        </Badge>
        <Badge variant="outline">
          摘要 AI {snapshot.secret_status.summary ? "已配置" : "待填写"}
        </Badge>
      </div>
      {snapshot.diagnostics.env_path && (
        <p className="form-hint mt-3 font-mono break-all">
          {snapshot.diagnostics.env_path}
        </p>
      )}
      <Separator className="form-separator" />
      {snapshot.configuration && <>
        <h3 className="section-heading">配置与诊断文件</h3>
        <p className="section-description">日志只记录操作阶段和错误类别，不记录密码、密钥或邮件正文。日志按大小轮换，错误单独保存。</p>
        <p className="form-hint font-mono break-all">{snapshot.configuration.config_path}</p>
        <p className="form-hint font-mono break-all">{snapshot.configuration.log_path}</p>
        <div className="form-footer">
          <Button variant="outline" onClick={() => void perform("open-config", api.openConfig)}>打开配置目录</Button>
          <Button variant="outline" onClick={() => void perform("open-logs", api.openLogs)}>打开日志目录</Button>
        </div>
        {snapshot.configuration.legacy_migration.pending > 0 && <div className="mt-4">
          <p className="form-hint">{snapshot.configuration.legacy_migration.pending} 项旧凭据待迁移。点击后可能请求系统授权；拒绝后不会在后台重复弹窗。旧钥匙串条目会保留。</p>
          <BusyButton variant="outline" busy={pending.has("migrate-credentials")} onClick={() => void perform("migrate-credentials", api.migrateCredentials, "迁移检查已完成，请查看剩余待迁移项")}>迁移旧凭据</BusyButton>
        </div>}
        {snapshot.configuration.legacy_migration.error && <p role="alert">{snapshot.configuration.legacy_migration.error}</p>}
        {snapshot.configuration.overrides.length > 0 && <div className="mt-4">
          <h4 className="section-heading">环境覆盖</h4>
          {snapshot.configuration.overrides.map((item) => <div className="mt-3" key={item.variable}>
            <p className="form-hint break-all">{item.field} · {item.variable} · {item.origin === "process_env" ? "启动环境（只读）" : ".env"}</p>
            {item.origin === "env_file" && <BusyButton size="sm" variant="outline" busy={pending.has(`override:${item.variable}`)} onClick={() => void perform(`override:${item.variable}`, () => api.clearOverride(item.variable), "已移除环境覆盖，恢复应用配置")}>改用应用配置</BusyButton>}
          </div>)}
        </div>}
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
          <NumberField
            label="保留天数"
            value={days}
            onValueChange={(value) => setDays(value)}

            min={1}
            max={365}
            required
            description="到期清理原文与播报记录。人脸特征通过“播报与在场”单独移除。"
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
                  "将删除原文、摘要与任务记录；保留邮件处理标识以避免重复分析和提醒。来源配置、凭据和本人身份保留。此操作无法撤销。",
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
