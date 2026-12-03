// Shared audio output device, headphone/ducking guards, caption mode and TTS provider selector.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import type { CaptionMode, SettingsPatch, SpeechProvider } from "@/lib/api"
import { ChoiceField, Preference } from "../form-controls"
import { Separator } from "@/components/ui/separator"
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
  activeProvider,
  busySettings,
  busyOutput,
  busyProvider,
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
  activeProvider: SpeechProvider
  busySettings: boolean
  busyOutput: boolean
  busyProvider: boolean
  onSaveSettings: (patch: SettingsPatch) => void
}) {
  useLanguage()
  return (
    <>
      <ChoiceField
        label={t("输出设备")}
        disabled={busyOutput}
        value={output}
        options={outputOptions}
        onChange={onOutputChange}
      />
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
      <Separator className="form-separator" />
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
            label: t("始终开启（播报同步显示，欠费自动纯字幕）"),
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
      <Separator className="form-separator" />
      {deviceError && (
        <p className="form-hint text-destructive" role="alert">
          {t("设备列表未能读取：")}
          {systemText(deviceError)}
        </p>
      )}
      <div className="minimax-sites" role="group" aria-label={t("语音服务商")}>
        <span>{t("语音服务商")}</span>
        {TTS_PROVIDERS.map((item) => (
          <button
            key={item.id}
            type="button"
            aria-pressed={activeProvider === item.id}
            disabled={busySettings || busyProvider}
            onClick={() => {
              if (item.id !== activeProvider) {
                onSaveSettings({ speech: { provider: item.id } })
              }
            }}
          >
            {item.label()}
          </button>
        ))}
      </div>
    </>
  )
}
