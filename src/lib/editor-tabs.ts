// Reveal the form tab containing an invalid field before moving keyboard focus to it.
import type { InvalidEvent } from "react"

const revealing = new WeakSet<HTMLFormElement>()

export function revealInvalidField(
  event: InvalidEvent<HTMLFormElement>,
  select: (section: string) => void
) {
  event.preventDefault()
  const form = event.currentTarget
  if (revealing.has(form)) return
  revealing.add(form)
  const field = event.target as HTMLInputElement
  const section = field.closest<HTMLElement>("[data-form-section]")?.dataset
    .formSection
  if (section) select(section)
  // Wait for React to reveal the selected panel before focusing its invalid control.
  requestAnimationFrame(() => {
    field.focus()
    revealing.delete(form)
  })
}
