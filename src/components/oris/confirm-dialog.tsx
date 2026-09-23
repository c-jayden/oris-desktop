// Shared confirmation UI for actions such as deleting data or playing private text.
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
  return (
    <Dialog
      open={Boolean(confirmation)}
      onOpenChange={(open) => {
        if (!open && !busy) onClose()
      }}
    >
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{confirmation?.title}</DialogTitle>
          <DialogDescription>{confirmation?.description}</DialogDescription>
        </DialogHeader>
        {error && (
          <Alert variant="destructive">
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        )}
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={onClose}>
            取消
          </Button>
          <BusyButton
            busy={busy}
            variant={confirmation?.destructive ? "destructive" : "default"}
            onClick={onConfirm}
          >
            {confirmation?.label}
          </BusyButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
