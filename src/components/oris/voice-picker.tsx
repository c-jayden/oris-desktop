// Discovery never changes the selected voice; selection remains an explicit form edit.
import { useEffect, useState } from "react"
import { api, type Voice } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { BusyButton, ChoiceField } from "./form-controls"

export function VoicePicker({ value, onChange, configured, addressChanged, disabled }: {
  value: string
  onChange: (id: string) => void
  configured: boolean
  addressChanged: boolean
  disabled?: boolean
}) {
  const [voices, setVoices] = useState<Voice[]>([])
  const [loading, setLoading] = useState(configured)
  const [error, setError] = useState("")
  const [revision, setRevision] = useState(0)
  useEffect(() => {
    if (!configured) return
    let active = true
    void api.voices().then(result => {
      if (active) { setVoices(result); setError("") }
    }).catch(reason => {
      if (active) { setVoices([]); setError(errorText(reason)) }
    }).finally(() => { if (active) setLoading(false) })
    return () => { active = false }
  }, [configured, revision])
  const selected = voices.find(voice => voice.id === value)
  const options = voices.map(voice => {
    const kind = voice.kind === "cloning" ? "克隆" : voice.kind === "generation" ? "生成" : "系统"
    const duplicate = voices.some(other => other.id !== voice.id && other.name === voice.name)
    return { value: voice.id, label: `${voice.name}${voice.kind !== "system" ? ` · ${kind}` : ""}${duplicate ? `（${voice.id}）` : ""}` }
  })
  if (value && !selected) {
    const name = value === "Chinese (Mandarin)_Gentleman" ? "温润男声" : value
    options.unshift({ value, label: `${name}（${loading || error || !configured ? "待核验" : "当前选择，未在列表中"}）` })
  }
  return <div className="voice-picker">
    <ChoiceField wrapOptions label="音色" value={value} onChange={onChange} options={options} disabled={disabled || loading || addressChanged || !voices.length} />
    <div className="voice-picker-status">
      <p className="form-hint" role={error ? "alert" : "status"}>
        {addressChanged ? "请先保存服务地址，再刷新音色。" : !configured ? "保存 API Key 后加载可用音色。" : loading ? "正在加载音色…" : error ? `音色加载失败：${error}。当前选择已保留。` : !voices.length ? "账号暂无可用音色，当前选择已保留。" : !selected && value ? "当前音色未出现在列表中，可保留或重新选择。" : ""}
      </p>
      <BusyButton type="button" size="sm" variant="ghost" busy={loading} disabled={disabled || !configured || addressChanged} onClick={() => { setLoading(true); setError(""); setRevision(n => n + 1) }}>刷新音色</BusyButton>
    </div>
  </div>
}
