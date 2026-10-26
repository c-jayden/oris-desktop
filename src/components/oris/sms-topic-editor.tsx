// Save ignored SMS topics in order and reconcile edits with the latest source revision.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useEffect, useRef, useState } from "react"
import type { Source } from "@/lib/api"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { X, Plus } from "lucide-react"

export function SmsTopicEditor({
  source,
  onBusyChange,
}: {
  source: Source
  onBusyChange: (busy: boolean) => void
}) {
  useLanguage()

  const { perform } = useWorkspace()
  const savedTopics = JSON.stringify(
    Array.isArray(source.config.exclude_keywords)
      ? source.config.exclude_keywords.filter(
          (value) => typeof value === "string"
        )
      : []
  )
  const [topics, setTopics] = useState<string[]>(() =>
    Array.isArray(source.config.exclude_keywords)
      ? source.config.exclude_keywords.filter(
          (value): value is string => typeof value === "string"
        )
      : []
  )
  const desired = useRef(topics)
  const savedRevision = useRef(source.revision ?? 0)
  const [input, setInput] = useState("")
  const [error, setError] = useState("")
  const [conflict, setConflict] = useState(false)
  const [validation, setValidation] = useState("")
  const [saving, setSaving] = useState(0)
  const queue = useRef<Promise<unknown>>(Promise.resolve())
  const version = useRef(0)
  const count = useRef(0)
  const alive = useRef(true)
  useEffect(() => {
    alive.current = true
    return () => {
      alive.current = false
      onBusyChange(false)
    }
  }, [onBusyChange])
  useEffect(() => {
    let active = true
    queueMicrotask(() => {
      if (active && count.current === 0 && !error) {
        savedRevision.current = source.revision ?? 0
        if (JSON.stringify(desired.current) !== savedTopics) {
          const values = JSON.parse(savedTopics) as string[]
          desired.current = values
          setTopics(values)
        }
      }
    })
    return () => {
      active = false
    }
  }, [savedTopics, error, source.revision])
  const commit = (next: string[]) => {
    desired.current = next
    setTopics(next)
    const request = ++version.current
    count.current++
    setSaving(count.current)
    onBusyChange(true)
    const run = async () => {
      let failure = t("未能确认保存结果，请重试。")
      let ok = false
      let stale = false
      try {
        ok = await perform(`sms-topics:${source.id}`, async () => {
          try {
            const saved = await api.saveSmsTopics(
              source.id,
              next,
              savedRevision.current
            )
            savedRevision.current = saved.revision ?? savedRevision.current
          } catch (reason) {
            failure = errorText(reason)
            stale = String(reason).includes("configuration_conflict")
            throw reason
          }
        })
      } catch (reason) {
        failure = errorText(reason)
      }
      count.current--
      if (alive.current) {
        setSaving(count.current)
        if (request === version.current) {
          setError(ok ? "" : failure)
          setConflict(!ok && stale)
          onBusyChange(!ok || count.current > 0)
        }
      }
    }
    queue.current = queue.current.then(run, run)
  }
  const add = () => {
    const value = input.trim()
    if (!value) return
    if (new TextEncoder().encode(value).length > 200 || /\p{Cc}/u.test(value)) {
      setValidation(t("主题过长或包含换行，请简短描述。"))
      return
    }
    if (
      desired.current.some(
        (topic) => topic.toLowerCase() === value.toLowerCase()
      )
    ) {
      setValidation(t("这个主题已添加。"))
      return
    }
    if (desired.current.length >= 50) {
      setValidation(t("最多添加 50 个主题。"))
      return
    }
    setInput("")
    setValidation("")
    setError("")
    commit([...desired.current, value])
  }
  return (
    <div className="sms-topic-editor">
      <Label htmlFor="sms-ignore-topic">{t("忽略这些主题的短信")}</Label>
      <div className="sms-topic-input">
        <Input
          id="sms-ignore-topic"
          value={input}
          onChange={(e) => setInput(e.target.value)}
          placeholder={t("添加要忽略的主题")}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              e.preventDefault()
              add()
            }
          }}
        />
        <Button
          type="button"
          variant="outline"
          aria-label={t("添加忽略主题")}
          disabled={!input.trim()}
          onClick={add}
        >
          <Plus data-icon="inline-start" />
          {t("添加")}
        </Button>
      </div>
      {topics.length > 0 && (
        <ul className="sms-topic-tags" aria-label={t("已添加的忽略主题")}>
          {topics.map((topic, index) => (
            <li key={`${topic}:${index}`}>
              <span>{topic}</span>
              <Button
                type="button"
                variant="ghost"
                size="icon-sm"
                aria-label={t("移除主题 {0}", [topic])}
                onClick={() => {
                  setError("")
                  commit(desired.current.filter((_, i) => i !== index))
                }}
              >
                <X />
              </Button>
            </li>
          ))}
        </ul>
      )}
      <p className="form-hint">
        {t(
          "忽略与主题直接相关的服务短信，不仅匹配字面词语。未添加主题时，不按主题忽略。"
        )}
      </p>
      {saving > 0 && (
        <p className="form-hint" role="status">
          {t("正在保存忽略主题…")}
        </p>
      )}
      {validation && (
        <p className="form-hint text-destructive" role="alert">
          {validation}
        </p>
      )}
      {error && (
        <div className="voice-save-error">
          <p className="form-hint text-destructive" role="alert">
            {t("忽略主题未保存：")}
            {systemText(error)}
          </p>
          {conflict ? (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={saving > 0}
              onClick={() => {
                const values = JSON.parse(savedTopics) as string[]
                desired.current = values
                savedRevision.current = source.revision ?? 0
                setTopics(values)
                setError("")
                setConflict(false)
                onBusyChange(false)
              }}
            >
              {t("重新载入已保存的主题")}
            </Button>
          ) : (
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={saving > 0}
              onClick={() => commit(desired.current)}
            >
              {t("重试保存")}
            </Button>
          )}
        </div>
      )}
    </div>
  )
}
