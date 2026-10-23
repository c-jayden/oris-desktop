// Presentation only: persisted accelerator names remain suitable for native registration.
const macModifiers: Record<string, { symbol: string; name: string }> = {
  Control: { symbol: "⌃", name: "Control" },
  Ctrl: { symbol: "⌃", name: "Control" },
  Alt: { symbol: "⌥", name: "Option" },
  Option: { symbol: "⌥", name: "Option" },
  Shift: { symbol: "⇧", name: "Shift" },
  Super: { symbol: "⌘", name: "Command" },
  Meta: { symbol: "⌘", name: "Command" },
  Command: { symbol: "⌘", name: "Command" },
  Cmd: { symbol: "⌘", name: "Command" },
}

export function shortcutDisplay(value: string, isMac: boolean) {
  const keys = value.split("+")
  return {
    text: isMac
      ? keys.map((key) => macModifiers[key]?.symbol ?? key).join("")
      : value,
    accessible: keys
      .map((key) => (isMac ? (macModifiers[key]?.name ?? key) : key))
      .join(" + "),
  }
}
