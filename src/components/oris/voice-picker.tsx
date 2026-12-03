import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Discovery never changes the selected voice; selection remains an explicit form edit.
import { useEffect, useId, useState } from "react"
import { api, type Voice } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { BusyButton } from "./form-controls"
import { Field, FieldLabel } from "@/components/ui/field"
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip"

export function VoicePicker({
  value,
  onChange,
  configured,
  addressChanged,
  disabled,
  language,
}: {
  language?: "zh" | "en"
  value: string
  onChange: (id: string) => void
  configured: boolean
  addressChanged: boolean
  disabled?: boolean
}) {
  useLanguage()

  const id = useId()
  const [voices, setVoices] = useState<Voice[]>([])
  const [loading, setLoading] = useState(configured)
  const [error, setError] = useState("")
  const [revision, setRevision] = useState(0)
  useEffect(() => {
    if (!configured) return
    let active = true
    void (revision ? api.voices(true) : api.voices())
      .then((result) => {
        if (active) {
          setVoices(
            result.filter(
              (voice) =>
                voice.kind === "system" &&
                (language
                  ? voice.language === language
                  : voice.language === "zh" || voice.language === "en") &&
                (voice.id.startsWith("English_") ||
                  voice.description.some((text) => text.trim()))
            )
          )
          setError("")
        }
      })
      .catch((reason) => {
        if (active) {
          setVoices([])
          setError(errorText(reason))
        }
      })
      .finally(() => {
        if (active) setLoading(false)
      })
    return () => {
      active = false
    }
  }, [configured, revision, language])
  const selected = voices.find((voice) => voice.id === value)
  const options = voices.map((voice, index) => ({
    value: voice.id,
    label:
      voice.name.trim() ||
      (voice.id.startsWith("English_")
        ? voice.id
        : t("未命名音色 {0}", [index + 1])),
    description: voice.description.filter((text) => text.trim()),
  }))
  const storedName =
    value === "Chinese (Mandarin)_Gentleman"
      ? t("温润男声")
      : value === "English_Trustworthy_Man"
        ? t("沉稳男声")
        : t("已保存的音色")
  const selectionLabel =
    options.find((option) => option.value === value)?.label ??
    (value
      ? loading || error || !configured
        ? t("{0}（待核验）", [storedName])
        : t("当前音色不符合筛选条件")
      : t("请选择音色"))
  return (
    <div className="voice-picker">
      <Field className="wrapped-choice">
        <FieldLabel htmlFor={id}>{t("音色")}</FieldLabel>
        <div className="field-choice-action">
          <Select
            value={value}
            onValueChange={onChange}
            disabled={disabled || loading || addressChanged || !voices.length}
          >
            <SelectTrigger id={id} className="w-full">
              <SelectValue>{selectionLabel}</SelectValue>
            </SelectTrigger>
            <SelectContent
              position="popper"
              className="wrapped-choice-options voice-options"
            >
              <TooltipProvider delayDuration={250}>
                <SelectGroup>
                  {options.map((option) =>
                    option.description.length ? (
                      <Tooltip key={option.value} disableHoverableContent>
                        <TooltipTrigger asChild>
                          <SelectItem
                            data-slot="select-item"
                            value={option.value}
                          >
                            {option.label}
                          </SelectItem>
                        </TooltipTrigger>
                        <TooltipContent
                          style={{ pointerEvents: "none" }}
                          className="voice-description-tooltip"
                          side="right"
                          align="start"
                          sideOffset={6}
                          collisionPadding={12}
                          hideWhenDetached
                        >
                          <div>
                            {option.description.map((text, index) => (
                              <p key={index}>{text}</p>
                            ))}
                          </div>
                        </TooltipContent>
                      </Tooltip>
                    ) : (
                      <SelectItem key={option.value} value={option.value}>
                        {option.label}
                      </SelectItem>
                    )
                  )}
                </SelectGroup>
              </TooltipProvider>
            </SelectContent>
          </Select>
          <BusyButton
            type="button"
            variant="ghost"
            busy={loading}
            disabled={disabled || !configured || addressChanged}
            onClick={() => {
              setLoading(true)
              setError("")
              setRevision((n) => n + 1)
            }}
          >
            {t("刷新音色")}
          </BusyButton>
        </div>
      </Field>
      <div className="voice-picker-status">
        <p className="form-hint" role={error ? "alert" : "status"}>
          {addressChanged
            ? t("请先保存服务地址，再刷新音色。")
            : !configured
              ? t("保存 API Key 后加载可用音色。")
              : loading
                ? t("正在加载音色…")
                : error
                  ? t("音色加载失败：{0}。当前选择已保留。", [error])
                  : !voices.length
                    ? t("没有可用的当前语言音色，已保留原设置。")
                    : !selected && value
                      ? t("当前音色不在此语言的列表中，请重新选择。")
                      : ""}
        </p>
      </div>
    </div>
  )
}
