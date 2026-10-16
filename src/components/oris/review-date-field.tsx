import { useId, useRef, useState } from "react"
import { format, parseISO } from "date-fns"
import { zhCN } from "date-fns/locale"
import { CalendarIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Calendar } from "@/components/ui/calendar"
import { Field, FieldLabel } from "@/components/ui/field"
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover"

export function ReviewDateField({label,value,onChange,min,max}:{label:string;value:string;onChange:(value:string)=>void;min?:Date;max:Date}) {
  const [open,setOpen]=useState(false)
  const id=useId(),selected=parseISO(value)
  const content=useRef<HTMLDivElement>(null)
  return <Field>
    <FieldLabel htmlFor={id}>{label}</FieldLabel>
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild><Button id={id} type="button" variant="outline" className="w-full justify-between" aria-label={label} data-value={value}>{format(selected,"yyyy年M月d日")}<CalendarIcon data-icon="inline-end" /></Button></PopoverTrigger>
      <PopoverContent ref={content} align="start" className="w-auto p-0" aria-label={`${label}日历`} onOpenAutoFocus={event=>{event.preventDefault();content.current?.querySelector<HTMLButtonElement>('[data-selected-single="true"]')?.focus()}}>
        <Calendar mode="single" required selected={selected} defaultMonth={selected} onSelect={date=>{onChange(format(date,"yyyy-MM-dd"));setOpen(false)}} locale={zhCN} autoFocus captionLayout="dropdown" endMonth={max}
          disabled={min ? [{before:min},{after:max}] : {after:max}}
          labels={{labelNav:()=>"日历导航",labelNext:()=>"下一月",labelPrevious:()=>"上一月",labelMonthDropdown:()=>"月份",labelYearDropdown:()=>"年份",labelDayButton:(date,modifiers)=>`${format(date,"yyyy年M月d日 EEEE",{locale:zhCN})}${modifiers.selected?"，已选择":""}`}} />
      </PopoverContent>
    </Popover>
  </Field>
}
