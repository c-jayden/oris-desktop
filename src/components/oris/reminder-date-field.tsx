// Keep the local date and time separate until the reminder is submitted.
import { format, isValid, parseISO } from "date-fns"
import { enUS, zhCN } from "date-fns/locale"
import { CalendarIcon } from "lucide-react"
import { useId, useState } from "react"
import { Button } from "@/components/ui/button"
import { Calendar } from "@/components/ui/calendar"
import { Field, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"

export function ReminderDateField({
  label,
  value,
  onChange,
  dateOnly = false,
}: {
  label: string
  value: string
  onChange: (v: string) => void
  dateOnly?: boolean
}) {
  const lang = useLanguage(),
    id = useId(),
    locale = lang === "en" ? enUS : zhCN
  const [open, setOpen] = useState(false)
  const [day, time = ""] = value.split("T")
  const parsed = parseISO(day),
    selected = isValid(parsed) ? parsed : undefined
  return (
    <Field>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <div className="flex flex-wrap items-center gap-2">
        <Popover open={open} onOpenChange={setOpen}>
          <PopoverTrigger asChild>
            <Button
              id={id}
              type="button"
              variant="outline"
              aria-label={label}
              data-value={day}
            >
              <CalendarIcon data-icon="inline-start" />
              {selected ? format(selected, "PPP", { locale }) : t("选择日期")}
            </Button>
          </PopoverTrigger>
          <PopoverContent align="start" className="w-auto p-0">
            <Calendar
              mode="single"
              required
              selected={selected}
              defaultMonth={selected}
              locale={locale}
              onSelect={(d) => {
                onChange(format(d, "yyyy-MM-dd") + "T" + (time || "09:00"))
                setOpen(false)
              }}
            />
          </PopoverContent>
        </Popover>
        {!dateOnly && (
          <Input
            className="w-auto"
            aria-label={t("{0}（时刻）", [label])}
            type="time"
            value={time}
            onChange={(e) => onChange(day + "T" + e.target.value)}
          />
        )}
      </div>
    </Field>
  )
}
