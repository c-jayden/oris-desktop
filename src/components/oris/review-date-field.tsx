// Connect an editable date value to the review calendar using the current interface locale.
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useId, useRef, useState } from "react"
import { format, parseISO } from "date-fns"
import { enUS, zhCN } from "date-fns/locale"
import { CalendarIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Calendar } from "@/components/ui/calendar"
import { Field, FieldLabel } from "@/components/ui/field"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"

export function ReviewDateField({
  label,
  value,
  onChange,
  min,
  max,
}: {
  label: string
  value: string
  onChange: (value: string) => void
  min?: Date
  max: Date
}) {
  const language = useLanguage()
  const locale = language === "en" ? enUS : zhCN

  const [open, setOpen] = useState(false)
  const id = useId(),
    selected = parseISO(value)
  const content = useRef<HTMLDivElement>(null)
  return (
    <Field>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild>
          <Button
            id={id}
            type="button"
            variant="outline"
            className="w-full justify-between"
            aria-label={label}
            data-value={value}
          >
            {format(selected, t("yyyy年M月d日"), { locale })}
            <CalendarIcon data-icon="inline-end" />
          </Button>
        </PopoverTrigger>
        <PopoverContent
          ref={content}
          align="start"
          className="w-auto p-0"
          aria-label={t("{0}日历", [label])}
          onOpenAutoFocus={(event) => {
            event.preventDefault()
            content.current
              ?.querySelector<HTMLButtonElement>(
                '[data-selected-single="true"]'
              )
              ?.focus()
          }}
        >
          <Calendar
            mode="single"
            required
            selected={selected}
            defaultMonth={selected}
            onSelect={(date) => {
              onChange(format(date, "yyyy-MM-dd"))
              setOpen(false)
            }}
            locale={locale}
            autoFocus
            captionLayout="dropdown"
            endMonth={max}
            disabled={min ? [{ before: min }, { after: max }] : { after: max }}
            labels={{
              labelNav: () => t("日历导航"),
              labelNext: () => t("下一月"),
              labelPrevious: () => t("上一月"),
              labelMonthDropdown: () => t("月份"),
              labelYearDropdown: () => t("年份"),
              labelDayButton: (date, modifiers) =>
                `${format(date, t("yyyy年M月d日 EEEE"), { locale })}${modifiers.selected ? t("，已选择") : ""}`,
            }}
          />
        </PopoverContent>
      </Popover>
    </Field>
  )
}
