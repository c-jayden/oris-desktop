import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Shared confirmation UI for destructive or irreversible changes.
import { useState } from "react"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { BusyButton } from "@/components/oris/form-controls"

export type Confirmation = {
  title: string
  description: string
  label: string
  destructive?: boolean
  onConfirm: () => Promise<void>
}

export function ConfirmDialog({
  confirmation,
  busy,
  error,
  onClose,
  onConfirm,
}: {
  confirmation: Confirmation | null
  busy: boolean
  error?: string
  onClose: () => void
  onConfirm: () => void
}) {
  useLanguage()

  const [retained, setRetained] = useState(confirmation)
  if (confirmation && confirmation !== retained) setRetained(confirmation)
  const content = confirmation ?? retained
  return (
    <Dialog
      open={Boolean(confirmation)}
      onOpenChange={(open) => {
        if (!open && !busy) onClose()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{systemText(content?.title)}</DialogTitle>
          <DialogDescription>
            {systemText(content?.description)}
          </DialogDescription>
        </DialogHeader>
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{systemText(error)}</AlertDescription>
          </Alert>
        )}
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={onClose}>
            {t("取消")}
          </Button>
          <BusyButton
            busy={busy}
            variant={content?.destructive ? "destructive" : "default"}
            onClick={onConfirm}
          >
            {systemText(content?.label)}
          </BusyButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
