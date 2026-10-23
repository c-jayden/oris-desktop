import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Own the dismiss timer so hover/focus resumes with a fresh three-second grace period.
import { useCallback, useEffect, useLayoutEffect, useRef } from "react"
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
  useLanguage()

  const timer = useRef<ReturnType<typeof setTimeout> | null>(null)
  const interaction = useRef({ hovered: false, focused: false })
  const activeId = useRef(feedback?.id)
  useLayoutEffect(() => {
    activeId.current = feedback?.id
  }, [feedback?.id])
  const dismiss = useRef(onDismiss)
  useEffect(() => {
    dismiss.current = onDismiss
  }, [onDismiss])
  const clear = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current)
    timer.current = null
  }, [])
  const schedule = useCallback(
    (duration: number) => {
      clear()
      if (interaction.current.hovered || interaction.current.focused) return
      const id = activeId.current
      timer.current = setTimeout(() => {
        timer.current = null
        if (id === activeId.current) dismiss.current()
      }, duration)
    },
    [clear]
  )
  useEffect(() => {
    if (feedback) schedule(feedback.error ? 5000 : 4000)
    else {
      clear()
      interaction.current = { hovered: false, focused: false }
    }
    return clear
  }, [
    feedback?.id,
    feedback?.message,
    feedback?.error,
    schedule,
    clear,
    feedback,
  ])
  return (
    <Toast.Provider label={t("操作提示")}>
      {createPortal(
        <>
          {feedback && (
            <Toast.Root
              open
              className="feedback-toast"
              data-error={feedback.error}
              duration={Infinity}
              type={feedback.error ? "foreground" : "background"}
              onOpenChange={(open) => {
                if (!open) {
                  clear()
                  onDismiss()
                }
              }}
              onPointerEnter={() => {
                interaction.current.hovered = true
                clear()
              }}
              onPointerLeave={() => {
                interaction.current.hovered = false
                schedule(3000)
              }}
              onFocusCapture={() => {
                interaction.current.focused = true
                clear()
              }}
              onBlurCapture={(event) => {
                if (
                  event.relatedTarget instanceof Node &&
                  event.currentTarget.contains(event.relatedTarget)
                )
                  return
                interaction.current.focused = false
                schedule(3000)
              }}
              onSwipeStart={(event) => event.preventDefault()}
            >
              {feedback.error ? (
                <CircleAlert aria-hidden="true" />
              ) : (
                <Check aria-hidden="true" />
              )}
              <Toast.Description
                className="feedback-toast-copy"
                tabIndex={feedback.error ? 0 : undefined}
              >
                {systemText(feedback.message)}
              </Toast.Description>
              <Toast.Close asChild>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label={t("关闭提示")}
                >
                  <X />
                </Button>
              </Toast.Close>
            </Toast.Root>
          )}
          <Toast.Viewport className="feedback-viewport" label={t("操作提示")} />
        </>,
        document.body
      )}
    </Toast.Provider>
  )
}
