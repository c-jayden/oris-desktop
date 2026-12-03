// Shared audio output device, headphone/ducking guards, caption mode and TTS provider selector.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import type { CaptionMode, SettingsPatch, SpeechProvider } from "@/lib/api"
import { ChoiceField, Preference } from "../form-controls"
import { TTS_PROVIDERS } from "./registry"

export function OutputCaptionControls({
  output,
  outputOptions,
  onOutputChange,
  deviceError,
  platform,
  duckOtherAudio,
  requireHeadphones,
  captionMode,
  busySettings,
  busyOutput,
  onSaveSettings,
}: {
  output: string
  outputOptions: { value: string; label: string }[]
  onOutputChange: (value: string) => void
  deviceError: string | null
  platform?: string
  duckOtherAudio: boolean
  requireHeadphones: boolean
  captionMode: CaptionMode
  busySettings: boolean
  busyOutput: boolean
  onSaveSettings: (patch: SettingsPatch) => void
}) {
  useLanguage()
  return (
    <>
      <div className="voice-settings-section">
        <div className="settings-group-header">
          <h3 className="settings-group-title">{t("输出与播报")}</h3>
        </div>
        <ChoiceField
          label={t("输出设备")}
          disabled={busyOutput}
          value={output}
          options={outputOptions}
          onChange={onOutputChange}
        />
        {deviceError && (
          <p className="form-hint text-destructive" role="alert">
            {t("设备列表未能读取：")}
            {systemText(deviceError)}
          </p>
        )}
        <div className="settings-group-toggles">
          {(platform === "macos" || platform === "windows") && (
            <Preference
              label={t("播报时降低其他媒体音量")}
              description={t(
                "播报期间调低系统默认输出设备上的音乐和视频音量，暂停或结束后恢复。"
              )}
              checked={duckOtherAudio}
              disabled={busySettings}
              onChange={(value) => onSaveSettings({ duck_other_audio: value })}
            />
          )}
          <Preference
            label={t("仅在接入耳机或外接音频时自动播报")}
            description={
              platform === "macos" || platform === "windows"
                ? t(
                    "切回本机外放扬声器或指定耳机断开时自动暂缓并积累消息，连回后汇总播报。"
                  )
                : t(
                    "请先在上方“输出设备”明确选择你的耳机；选择系统默认输出时将保守暂缓自动播报，耳机断开后自动积累消息。"
                  )
            }
            checked={requireHeadphones}
            disabled={busySettings}
            onChange={(value) => onSaveSettings({ require_headphones: value })}
          />
        </div>
      </div>
      <div className="voice-settings-section">
        <div className="settings-group-header">
          <h3 className="settings-group-title">{t("桌面字幕")}</h3>
        </div>
        <ChoiceField
          label={t("字幕显示模式")}
          value={captionMode}
          disabled={busySettings}
          onChange={(value) =>
            onSaveSettings({ caption_mode: value as CaptionMode })
          }
          options={[
            {
              value: "always",
              label: t("始终开启（播报同步显示，静音或欠费时显示纯字幕）"),
            },
            {
              value: "when_muted_or_unavailable",
              label: t("静音、会议或语音不可用时显示纯字幕"),
            },
            {
              value: "billing_fallback_only",
              label: t("仅在语音欠费或额度不足时显示纯字幕"),
            },
            { value: "off", label: t("关闭") },
          ]}
          description={t(
            "使用不抢占焦点的桌面悬浮字幕胶囊，锁屏、离开或定时勿扰期间不会弹出。"
          )}
        />
      </div>
    </>
  )
}

export function SpeechProviderSelector({
  activeProvider,
  disabled,
  onSelect,
}: {
  activeProvider: SpeechProvider
  disabled: boolean
  onSelect: (provider: SpeechProvider) => void
}) {
  useLanguage()
  return (
    <div className="minimax-sites" role="group" aria-label={t("语音服务商")}>
      {TTS_PROVIDERS.map((item) => (
        <button
          key={item.id}
          type="button"
          aria-pressed={activeProvider === item.id}
          disabled={disabled}
          onClick={() => {
            if (item.id !== activeProvider) {
              onSelect(item.id)
            }
          }}
        >
          {item.label()}
        </button>
      ))}
    </div>
  )
}
