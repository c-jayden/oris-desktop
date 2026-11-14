// Keep IME keystrokes inside the native editor before document-level overlay handlers.
export function installImeKeyboardGuard(target: Window = window) {
  let composing: Element | null = null
  let endedTarget: Element | null = null
  let endedAt = -Infinity
  const heldImeKeys = new Set<string>()
  let blockedForm: Element | null = null
  let blockSubmitUntil = -Infinity
  const editable = (eventTarget: EventTarget | null) =>
    eventTarget instanceof Element
      ? eventTarget.closest(
          'input, textarea, [contenteditable=""], [contenteditable="true"], [role="textbox"]'
        )
      : null
  const clear = () => {
    composing = null
    heldImeKeys.clear()
    blockedForm = null
    blockSubmitUntil = -Infinity
    endedTarget = null
    endedAt = -Infinity
  }
  const start = (event: CompositionEvent) => {
    if (!editable(event.target)) return
    composing = editable(event.target)
    endedTarget = null
  }
  const end = (event: CompositionEvent) => {
    if (!editable(event.target)) return
    composing = null
    endedTarget = editable(event.target)
    endedAt = performance.now()
  }
  const keydown = (event: KeyboardEvent) => {
    const editor =
      editable(event.target) ?? editable(target.document.activeElement)
    if (!editor) return
    // WebKit may send compositionend before the matching Escape/Enter keydown.
    const endingKey =
      (event.key === "Escape" || event.key === "Enter") &&
      endedTarget === editor &&
      performance.now() - endedAt < 80
    if (
      heldImeKeys.has(event.key) ||
      event.isComposing ||
      event.keyCode === 229 ||
      composing === editor ||
      endingKey
    ) {
      // Do not preventDefault: the input method still needs to cancel/commit its text.
      if (event.key === "Enter" || event.key === "Escape")
        heldImeKeys.add(event.key)
      if (event.key === "Enter") {
        blockedForm = editor.closest("form")
        blockSubmitUntil = performance.now() + 80
      }
      event.stopImmediatePropagation()
      return
    }
    endedTarget = null
    blockedForm = null
  }
  const keyup = (event: KeyboardEvent) => {
    heldImeKeys.delete(event.key)
    if (event.key === "Escape" || event.key === "Enter") {
      endedTarget = null
      endedAt = -Infinity
    }
  }
  const submit = (event: SubmitEvent) => {
    if (event.target === blockedForm && performance.now() < blockSubmitUntil) {
      event.preventDefault()
      event.stopImmediatePropagation()
    }
  }
  target.addEventListener("submit", submit, true)
  const focus = (event: FocusEvent) => {
    if (
      (composing || endedTarget) &&
      editable(event.target) !== (composing || endedTarget)
    )
      clear()
  }
  target.addEventListener("focusin", focus, true)
  target.addEventListener("compositionstart", start, true)
  target.addEventListener("compositionend", end, true)
  target.addEventListener("keydown", keydown, true)
  target.addEventListener("keyup", keyup, true)
  target.addEventListener("pointerdown", clear, true)
  target.addEventListener("blur", clear)
  return () => {
    target.removeEventListener("submit", submit, true)
    target.removeEventListener("focusin", focus, true)
    target.removeEventListener("compositionstart", start, true)
    target.removeEventListener("compositionend", end, true)
    target.removeEventListener("keydown", keydown, true)
    target.removeEventListener("keyup", keyup, true)
    target.removeEventListener("pointerdown", clear, true)
    target.removeEventListener("blur", clear)
  }
}
