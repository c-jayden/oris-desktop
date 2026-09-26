// Record explicit key combinations and let the backend validate global registration.
import { useState, type KeyboardEvent } from "react"
import { useWorkspace } from "@/lib/workspace"
import { type Settings } from "@/lib/api"
import { Button } from "@/components/ui/button"
import { BusyButton } from "@/components/oris/form-controls"
import { Alert, AlertDescription } from "@/components/ui/alert"

function recordedShortcut(event: KeyboardEvent<HTMLButtonElement>): string | null {
  if (!event.ctrlKey && !event.metaKey && !event.altKey) return null
  const special: Record<string, string> = {
    Space: "Space", Enter: "Enter", Backspace: "Backspace", Delete: "Delete",
    Home: "Home", End: "End", PageUp: "PageUp", PageDown: "PageDown",
    ArrowUp: "Up", ArrowDown: "Down", ArrowLeft: "Left", ArrowRight: "Right",
  }
  const key = /^Key[A-Z]$/.test(event.code) ? event.code.slice(3)
    : /^Digit[0-9]$/.test(event.code) ? event.code.slice(5)
      : /^F([1-9]|1[0-9]|2[0-4])$/.test(event.code) ? event.code
        : special[event.code]
  if (!key) return null
  return [event.ctrlKey ? "Control" : null, event.metaKey ? "Super" : null, event.altKey ? "Alt" : null, event.shiftKey ? "Shift" : null, key].filter(Boolean).join("+")
}

export function ShortcutSettings() {
  const { snapshot, saveSettings, pending } = useWorkspace()
  const [shortcuts, setShortcuts] = useState<Settings["shortcuts"]>(snapshot.settings.shortcuts)
  const [recording, setRecording] = useState<keyof Settings["shortcuts"] | null>(null)
  const [error, setError] = useState("")
  const fields = [{ key: "check_and_speak", label: "检查并播报" }, { key: "toggle_mute", label: "切换静音" }] as const
  return (
    <form className="flex flex-col gap-4" onSubmit={(event) => {
      event.preventDefault()
      if (shortcuts.check_and_speak && shortcuts.check_and_speak === shortcuts.toggle_mute) {
        setError("两个操作不能使用相同的快捷键。")
        return
      }
      setError("")
      void saveSettings({ shortcuts }, "快捷键已保存")
    }}>
      <h3 className="section-heading">全局快捷键</h3>
      <p className="section-description">在其他应用中也能唤起 ORIS。点击录制，再按下包含 Ctrl、Command 或 Alt 的组合键；Esc 取消。系统占用或冲突会在保存时提示。</p>
      {fields.map(({ key, label }) => (
        <div key={key} className="flex flex-wrap items-center justify-between gap-3">
          <div><strong className="text-sm">{label}</strong><p className="form-hint">{shortcuts[key] || "未设置"}</p></div>
          <div className="flex gap-2">
            <Button type="button" variant={recording === key ? "default" : "outline"} aria-label={`录制${label}快捷键`} onClick={() => { setError(""); setRecording(key) }} onBlur={() => setRecording(null)} onKeyDown={(event) => {
              if (recording !== key) return
              if (event.key === "Escape") { event.preventDefault(); setRecording(null); return }
              if (event.key === "Tab" && !event.ctrlKey && !event.metaKey && !event.altKey) return
              event.preventDefault()
              const shortcut = recordedShortcut(event)
              if (!shortcut) {
                if (!["Control", "Meta", "Alt", "Shift"].includes(event.key))
                  setError("请使用 Ctrl、Command 或 Alt 加字母、数字、方向键或功能键。")
                return
              }
              setError("")
              setShortcuts((current) => ({ ...current, [key]: shortcut }))
              setRecording(null)
            }}>{recording === key ? "请按组合键…" : "录制"}</Button>
            <Button type="button" variant="ghost" disabled={!shortcuts[key]} aria-label={`清除${label}快捷键`} onClick={() => setShortcuts((current) => ({ ...current, [key]: null }))}>清除</Button>
          </div>
        </div>
      ))}
      {(error || snapshot.shortcut_error) && <Alert variant="destructive"><AlertDescription role="alert">{error || snapshot.shortcut_error}</AlertDescription></Alert>}
      <div className="form-footer"><BusyButton type="submit" busy={pending.has("settings")} disabled={Boolean(recording)}>保存快捷键</BusyButton></div>
    </form>
  )
}
