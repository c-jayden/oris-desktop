// Edit notification AI, sender-only and debounce options inside the source editor.
import { NumberField, Preference } from "@/components/oris/form-controls"
import { t } from "@/lib/i18n"
import type { NotificationOptionsValue } from "@/lib/api"

export function NotificationOptions({
  value,
  onChange,
  aiConfigured,
}: {
  value: NotificationOptionsValue
  onChange: (value: NotificationOptionsValue) => void
  aiConfigured: boolean
}) {
  return (
    <div className="flex flex-col gap-3">
      <Preference
        label={t("仅播报发件人")}
        description={t(
          "只提示应用和可识别的发件人，不整理或朗读正文。保存后也会合并已有待播消息，正文按时间保留在本机；无法识别发件人时只提示应用。"
        )}
        checked={value.sender_only}
        onChange={(sender_only) => onChange({ ...value, sender_only })}
      />
      <Preference
        label={t("使用 AI 整理消息")}
        description={
          value.sender_only
            ? t("仅播报发件人已开启，无需 AI；关闭该模式后沿用此设置。")
            : t(
                "开启后整理新通知和已收录的待播消息；已播完或已处理的消息不会重新入队。"
              )
        }
        checked={value.summary_enabled}
        disabled={value.sender_only}
        onChange={(summary_enabled) => onChange({ ...value, summary_enabled })}
      />
      {!value.sender_only && value.summary_enabled && !aiConfigured && (
        <p className="form-hint">
          {t("摘要 AI 尚未配置。消息会保存，等待配置完成后重试摘要。")}
        </p>
      )}
      <p className="form-hint">
        {t(
          "离开期间积累的待播通知，会在返回后先按应用和发件人合并，再整理播报，不受连续通知等待时间限制。无法识别发件人的消息单独保留。"
        )}
      </p>
      <Preference
        label={t("合并同一发件人的连续通知")}
        description={t(
          "每个应用和发件人分别计时，新消息重新开始等待。合并后只显示一个条目，正文按时间排序；无法识别发件人时单独保留。"
        )}
        checked={value.debounce_enabled}
        onChange={(debounce_enabled) =>
          onChange({ ...value, debounce_enabled })
        }
      />
      {value.debounce_enabled && (
        <NumberField
          label={t("等待后续消息（秒）")}
          value={value.debounce_seconds}
          min={1}
          max={60}
          required
          onValueChange={(debounce_seconds) =>
            onChange({ ...value, debounce_seconds })
          }
        />
      )}
    </div>
  )
}
