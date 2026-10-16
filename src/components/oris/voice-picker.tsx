// Discovery never changes the selected voice; selection remains an explicit form edit.
import { useEffect, useId, useState } from "react"
import { api, type Voice } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { BusyButton } from "./form-controls"
import { Field, FieldLabel } from "@/components/ui/field"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip"

export function VoicePicker({ value, onChange, configured, addressChanged, disabled }: {
  value: string
  onChange: (id: string) => void
  configured: boolean
  addressChanged: boolean
  disabled?: boolean
}) {
  const id = useId()
  const [voices, setVoices] = useState<Voice[]>([])
  const [loading, setLoading] = useState(configured)
  const [error, setError] = useState("")
  const [revision, setRevision] = useState(0)
  useEffect(() => {
    if (!configured) return
    let active = true
    void api.voices().then(result => {
      if (active) { setVoices(result.filter(voice => voice.kind === "system")); setError("") }
    }).catch(reason => {
      if (active) { setVoices([]); setError(errorText(reason)) }
    }).finally(() => { if (active) setLoading(false) })
    return () => { active = false }
  }, [configured, revision])
  const selected = voices.find(voice => voice.id === value)
  const options = voices.map((voice, index) => ({ value: voice.id, label: voice.name.trim() || `未命名音色 ${index + 1}`, description: voice.description.filter(text => text.trim()) }))
  if (value && !selected) {
    const name = value === "Chinese (Mandarin)_Gentleman" ? "温润男声" : "已保存的音色"
    options.unshift({ value, label: `${name}（${loading || error || !configured ? "待核验" : "未在系统列表中"}）`, description: [] })
  }
  return <div className="voice-picker">
    <Field className="wrapped-choice">
      <FieldLabel htmlFor={id}>音色</FieldLabel>
      <div className="field-choice-action">
        <Select value={value} onValueChange={onChange} disabled={disabled || loading || addressChanged || !voices.length}>
          <SelectTrigger id={id} className="w-full"><SelectValue>{options.find(option => option.value === value)?.label}</SelectValue></SelectTrigger>
          <SelectContent position="popper" className="wrapped-choice-options voice-options">
            <TooltipProvider delayDuration={250}>
              <SelectGroup>{options.map(option => option.description.length ? <Tooltip key={option.value} disableHoverableContent>
                <TooltipTrigger asChild><SelectItem data-slot="select-item" value={option.value}>{option.label}</SelectItem></TooltipTrigger>
                <TooltipContent style={{ pointerEvents: "none" }} className="voice-description-tooltip" side="right" align="start" sideOffset={6} collisionPadding={12} hideWhenDetached>
                  <div>{option.description.map((text, index) => <p key={index}>{text}</p>)}</div>
                </TooltipContent>
              </Tooltip> : <SelectItem key={option.value} value={option.value}>{option.label}</SelectItem>)}</SelectGroup>
            </TooltipProvider>
          </SelectContent>
        </Select>
        <BusyButton type="button" variant="ghost" busy={loading} disabled={disabled || !configured || addressChanged} onClick={() => { setLoading(true); setError(""); setRevision(n => n + 1) }}>刷新音色</BusyButton>
      </div>
    </Field>
    <div className="voice-picker-status">
      <p className="form-hint" role={error ? "alert" : "status"}>
        {addressChanged ? "请先保存服务地址，再刷新音色。" : !configured ? "保存 API Key 后加载可用音色。" : loading ? "正在加载音色…" : error ? `音色加载失败：${error}。当前选择已保留。` : !voices.length ? "未查询到系统音色，当前选择已保留。" : !selected && value ? "当前音色未出现在系统列表中，可保留或重新选择。" : ""}
      </p>
    </div>
  </div>
}
