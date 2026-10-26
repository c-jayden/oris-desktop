// Save the shared language used by the interface, AI summaries and automatic speech.
import { useEffect, useRef, useState } from "react"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText } from "@/lib/presentation"
import { systemText, t, type Language } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { ChoiceField } from "./form-controls"
import { Button } from "@/components/ui/button"

// Shared by General and Voice. A narrow patch preserves concurrent preferences.
export function AppLanguageSettings() {
  useLanguage()
  const { snapshot, perform, pending } = useWorkspace()
  const [draft, setDraft] = useState<Language | null>(null)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState("")
  const busy = useRef(false)
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
    }
  }, [])
  const value = draft ?? snapshot.settings.output_language ?? "zh"
  const save = async (next: Language) => {
    if (busy.current) return
    busy.current = true
    setDraft(next)
    setSaving(true)
    let failure = t("保存未完成，请重试。")
    const ok = await perform("app-language", async () => {
      try {
        return await api.settings({ output_language: next })
      } catch (reason) {
        failure = errorText(reason)
        throw reason
      }
    })
    busy.current = false
    if (alive.current) {
      setSaving(false)
      setError(ok ? "" : failure)
      if (ok) setDraft(null)
    }
  }
  return (
    <div className="app-language-setting">
      <ChoiceField
        label={t("应用语言")}
        value={value}
        disabled={saving || pending.has("test-minimax")}
        options={[
          { value: "zh", label: "中文" },
          { value: "en", label: "English" },
        ]}
        onChange={(next) => void save(next as Language)}
      />
      <p className="form-hint mt-2">
        {t("用于整个应用界面、AI 摘要和自动播报；切换后请选择对应语言的音色。")}
      </p>
      {saving && (
        <p className="form-hint" role="status">
          {t("正在保存语言设置…")}
        </p>
      )}
      {error && (
        <div className="voice-save-error">
          <p className="form-hint text-destructive" role="alert">
            {t("语言未保存：{0}", [systemText(error)])}
          </p>
          <Button
            size="sm"
            variant="ghost"
            disabled={saving}
            onClick={() => void save(value)}
          >
            {t("重试")}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            disabled={saving}
            onClick={() => {
              setDraft(null)
              setError("")
            }}
          >
            {t("放弃未保存的更改")}
          </Button>
        </div>
      )}
    </div>
  )
}
