// Radix handles announcements, Escape, and pausing the timer on hover or focus.
import { Toast } from "radix-ui"
import { createPortal } from "react-dom"
import { Check, CircleAlert, X } from "lucide-react"
import { Button } from "@/components/ui/button"

export function FeedbackToast({
  feedback,
  onDismiss,
}: {
  feedback: { id: number; message: string; error: boolean } | null
  onDismiss: () => void
}) {
  return (
    <Toast.Provider label="操作提示">
      {createPortal(
        <>
          {feedback && (
            <Toast.Root
              key={feedback.id}
              className="feedback-toast"
              data-error={feedback.error}
              duration={feedback.error ? Infinity : 4000}
              type={feedback.error ? "foreground" : "background"}
              onOpenChange={(open) => {
                if (!open) onDismiss()
              }}
            >
              {feedback.error ? (
                <CircleAlert aria-hidden="true" />
              ) : (
                <Check aria-hidden="true" />
              )}
              <Toast.Description className="feedback-toast-copy">
                {feedback.message}
              </Toast.Description>
              <Toast.Close asChild>
                <Button variant="ghost" size="icon-sm" aria-label="关闭提示">
                  <X />
                </Button>
              </Toast.Close>
            </Toast.Root>
          )}
          <Toast.Viewport className="feedback-viewport" label="操作提示" />
        </>,
        document.body
      )}
    </Toast.Provider>
  )
}
