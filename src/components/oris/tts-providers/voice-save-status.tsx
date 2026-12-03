import { systemText, t } from "@/lib/i18n"
import { Button } from "@/components/ui/button"

export type VoiceSaveKind = "voice" | "output" | "key" | "parameters"

type Props = {
  saving: boolean
  hasPasted: boolean
  errors: Partial<Record<VoiceSaveKind, string>>
  onRetry: (kind: "voice" | "output" | "key") => void
  onDiscard: () => void
}

export function VoiceSaveStatus({
  saving,
  hasPasted,
  errors,
  onRetry,
  onDiscard,
}: Props) {
  const visibleErrors = Object.entries(errors).filter(
    ([kind]) => kind !== "parameters"
  ) as Array<["voice" | "output" | "key", string]>

  return (
    <div aria-live="polite" className="voice-save-status">
      {saving && !hasPasted && (
        <p className="form-hint" role="status">
          {t("正在保存声音设置…")}
        </p>
      )}
      {visibleErrors.map(([kind, message]) => (
        <div className="voice-save-error" key={kind}>
          <p className="form-hint text-destructive" role="alert">
            {kind === "key"
              ? t("密钥")
              : kind === "voice"
                ? t("音色")
                : t("输出设备")}
            {t("未保存：")}
            {systemText(message)}
          </p>
          <Button
            size="sm"
            variant="ghost"
            disabled={saving}
            onClick={() => onRetry(kind)}
          >
            {t("重试")}
          </Button>
        </div>
      ))}
      {visibleErrors.length > 0 && (
        <Button size="sm" variant="ghost" disabled={saving} onClick={onDiscard}>
          {t("放弃未保存的更改")}
        </Button>
      )}
    </div>
  )
}
