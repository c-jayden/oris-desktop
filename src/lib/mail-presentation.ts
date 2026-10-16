export function mailLocalTime(value: string | undefined, timeZone?: string): string {
  if (!value?.trim()) return "时间未提供"
  const raw = value.trim()
  const timestamp = Date.parse(raw)
  if (!Number.isFinite(timestamp)) return `${raw}（时间格式待核对）`
  if (!/(?:[+-]\d{2}:?\d{2}|\b(?:GMT|UTC)|Z\s*$)/i.test(raw)) return `${raw}（时区未提供）`
  return new Intl.DateTimeFormat("zh-CN", { year:"numeric",month:"2-digit",day:"2-digit",hour:"2-digit",minute:"2-digit",timeZoneName:"short", ...(timeZone ? {timeZone} : {}) }).format(new Date(timestamp))
}
export function visibleDeadline(value: string | null | undefined): string | null {
  const text=value?.trim()
  if (!text || /^(?:原文)?(?:未提供(?:明确)?(?:截止时间|截止日期)?|未说明|暂无|无|不适用)$|^(?:none|unknown|not specified|n\/a)$/i.test(text)) return null
  const temporal = /\d{4}[-/]\d{1,2}[-/]\d{1,2}|\d+\s*(?:年|月|日|号|点|时|小时|分钟|天|周|hours?|days?|weeks?)|(?:今天|明天|后天|月底|周[一二三四五六日天]|星期[一二三四五六日天])|\b(?:tomorrow|today|monday|tuesday|wednesday|thursday|friday|saturday|sunday)\b|(?:january|february|march|april|may|june|july|august|september|october|november|december|jan|feb|mar|apr|jun|jul|aug|sep|oct|nov|dec)\s*\d|\d{1,2}:\d{2}/i
  return temporal.test(text) ? text : null
}
