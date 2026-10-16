// Record explicit key combinations and let the backend validate global registration.
import { useEffect, useRef, useState, type KeyboardEvent } from "react"
import { useWorkspace } from "@/lib/workspace"
import { api, type Settings } from "@/lib/api"
import { Button } from "@/components/ui/button"
import { X } from "lucide-react"
import { shortcutDisplay } from "@/lib/shortcut-display"
import { errorText } from "@/lib/presentation"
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
  const { snapshot, perform, pending } = useWorkspace()
  const [recording,setRecording]=useState<keyof Settings["shortcuts"]|null>(null)
  const [error,setError]=useState("")
  const isMac = /Mac|iPhone|iPad/.test(navigator.platform)
  const modifierHint = isMac ? "⌃、⌘ 或 ⌥" : "Ctrl 或 Alt"
  useEffect(() => {
    if (!recording) return
    const cancel = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "Escape") return
      event.preventDefault(); event.stopImmediatePropagation(); setRecording(null); setError("")
    }
    window.addEventListener("keydown", cancel, true)
    return () => window.removeEventListener("keydown", cancel, true)
  }, [recording])
  const saving=useRef(false)
  const busy=pending.has("shortcut-save")
  const fields=[{key:"check_and_speak",label:"检查并播报"},{key:"toggle_mute",label:"切换静音"}] as const
  const save=async(key:keyof Settings["shortcuts"],value:string|null)=>{
    if(saving.current)return
    if(value && Object.entries(snapshot.settings.shortcuts).some(([other,current])=>other!==key&&current===value)){setError("两个操作不能使用相同的快捷键。");setRecording(null);return}
    saving.current=true;setRecording(null);setError("")
    try { await perform("shortcut-save",async()=>{try {await api.settings({shortcuts:{[key]:value}})}catch(e){setError(errorText(e));throw e}}) }
    finally {saving.current=false}
  }
  return <section className="flex flex-col gap-4">
    <div className="settings-section-intro">
    <h3 className="section-heading">全局快捷键</h3>
    <p className="section-description">点击快捷键框录入，包含 {modifierHint}。录入或清除后立即保存；Esc 取消，冲突时保留原值。</p>
    </div>
    <div className="shortcut-settings-grid">
    {fields.map(({key,label})=><div key={key} className="shortcut-setting-row">
      <strong className="text-sm">{label}</strong>
      <div className="shortcut-box" data-recording={recording===key} aria-busy={busy}>
        <button type="button" className="shortcut-capture" aria-label={`录入${label}快捷键${snapshot.settings.shortcuts[key] ? `，当前 ${shortcutDisplay(snapshot.settings.shortcuts[key], isMac).accessible}` : ""}`} disabled={busy} onClick={event=>{event.currentTarget.focus();setError("");setRecording(key)}} onBlur={()=>setRecording(null)} onKeyDown={event=>{
          if(recording!==key)return
          if(event.key==="Escape"){event.preventDefault();event.stopPropagation();setRecording(null);return}
          if(event.key==="Tab"&&!event.ctrlKey&&!event.metaKey&&!event.altKey)return
          event.preventDefault(); event.stopPropagation()
          const value=recordedShortcut(event)
          if(!isMac && !event.ctrlKey && !event.altKey){setError(`请使用 ${modifierHint} 加字母、数字、方向键或功能键。`);return}
          if(!value){if(!["Control","Meta","Alt","Shift"].includes(event.key))setError(`请使用 ${modifierHint} 加字母、数字、方向键或功能键。`);return}
          void save(key,value)
        }}>
          {recording===key ? <span>请按组合键，Esc 取消…</span> : (snapshot.settings.shortcuts[key] ? shortcutDisplay(snapshot.settings.shortcuts[key], isMac).text : null) || <span><span className="shortcut-empty-idle">未设置</span><span className="shortcut-empty-hint">录入快捷键</span></span>}
        </button>
        {snapshot.settings.shortcuts[key] && recording!==key && <Button className="shortcut-clear" type="button" variant="ghost" size="icon-sm" disabled={busy} aria-label={`清除${label}快捷键`} onClick={event=>{event.stopPropagation();void save(key,null)}}><X /></Button>}
      </div>
    </div>)}
    </div>
    {(error||snapshot.shortcut_error) && <Alert variant="destructive"><AlertDescription role="alert">{error||snapshot.shortcut_error}</AlertDescription></Alert>}
  </section>
}
