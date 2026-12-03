// Dedicated sample-speech audition sheet extracted from VoiceSettings.
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { BusyButton } from "../form-controls"
import { SampleStatus } from "../sample-status"
import { Button } from "@/components/ui/button"
import { Field, FieldLabel } from "@/components/ui/field"
import {
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
} from "@/components/ui/sheet"
import { Textarea } from "@/components/ui/textarea"

export function AuditionSheet({
  sample,
  onSampleChange,
  configured,
  blocked,
  sampleActive,
  busy,
  onConfigureMiniMax,
  onClose,
  onClosed,
  onSubmit,
}: {
  sample: string
  onSampleChange: (value: string) => void
  configured: boolean
  blocked: boolean
  sampleActive: boolean
  busy: boolean
  onConfigureMiniMax: () => void
  onClose: () => void
  onClosed: (event: Event) => void
  onSubmit: () => void
}) {
  useLanguage()
  return (
    <SheetContent
      className="info-sheet voice-audition-sheet"
      onCloseAutoFocus={onClosed}
    >
      <SheetHeader>
        <SheetTitle>{t("试听一句话")}</SheetTitle>
        <SheetDescription>
          {t("试听会消耗 MiniMax 语音用量，并遵守当前播报规则。")}
        </SheetDescription>
      </SheetHeader>
      <div className="info-sheet-body">
        <Field>
          <FieldLabel htmlFor="voice-sample">{t("试听文本")}</FieldLabel>
          <Textarea
            id="voice-sample"
            value={sample}
            onChange={(event) => onSampleChange(event.target.value)}
            rows={5}
            maxLength={2000}
          />
        </Field>
        {!configured && (
          <Button variant="link" onClick={onConfigureMiniMax}>
            {t("先配置 MiniMax 语音服务")}
          </Button>
        )}
        {blocked && <p className="form-hint">{t("请先完成保存，再试听。")}</p>}
        <SampleStatus />
      </div>
      <SheetFooter className="voice-audition-actions">
        <Button variant="outline" onClick={onClose}>
          {t("关闭试听")}
        </Button>
        <BusyButton
          variant="outline"
          disabled={blocked || !sample.trim() || !configured || sampleActive}
          busy={busy}
          onClick={onSubmit}
        >
          {sampleActive ? t("试听已在队列中") : t("加入试听队列")}
        </BusyButton>
      </SheetFooter>
    </SheetContent>
  )
}
