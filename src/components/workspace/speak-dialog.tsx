import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Collect text for an explicit manual utterance and submit it through the shared workspace action flow.
import { BusyButton } from "@/components/oris/form-controls"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import {
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { AudioLines } from "lucide-react"
import { useState, type FormEvent } from "react"

// Queue exact text supplied by the user, without asking the summary AI to rewrite it.
export function SpeakDialog({
  open,
  onClose,
}: {
  open: boolean
  onClose: () => void
}) {
  useLanguage()

  const { perform, pending } = useWorkspace()
  const [text, setText] = useState("")
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (!text.trim()) return
    const ok = await perform(
      "speak",
      () => api.speak(text.trim()),
      t("文本已加入播报队列")
    )
    if (ok) {
      setText("")
      onClose()
    }
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!value && !pending.has("speak")) onClose()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{t("让 ORIS 说一句话")}</DialogTitle>
          <DialogDescription>
            {t("文本会原样进入队列，不经过 AI 改写。")}
          </DialogDescription>
        </DialogHeader>
        <form
          onSubmit={(event) => {
            void submit(event)
          }}
        >
          <FieldGroup>
            <Field>
              <FieldLabel htmlFor="speak-text">{t("播报内容")}</FieldLabel>
              <Textarea
                id="speak-text"
                value={text}
                onChange={(event) => setText(event.target.value)}
                placeholder={t("写下你希望 ORIS 说的话…")}
                rows={5}
                maxLength={10000}
                required
                autoFocus
              />
              <FieldDescription>
                {t(
                  "自动播放仍遵守在场、锁屏和勿扰规则。也可以在待播消息里手动播放。"
                )}
              </FieldDescription>
            </Field>
          </FieldGroup>

          <DialogFooter className="mt-6">
            <Button
              variant="outline"
              type="button"
              onClick={onClose}
              disabled={pending.has("speak")}
            >
              {t("取消")}
            </Button>
            <BusyButton
              type="submit"
              busy={pending.has("speak")}
              disabled={!text.trim()}
            >
              <AudioLines data-icon="inline-start" />
              {t("加入播报队列")}
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
