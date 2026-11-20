import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Small shared form controls for busy buttons, choices, and settings rows.
import {
  useId,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react"
import { ChevronDown, ChevronUp, LoaderCircle } from "lucide-react"
import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import {
  InputGroup,
  InputGroupAddon,
  InputGroupButton,
  InputGroupInput,
} from "@/components/ui/input-group"
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"
import { cn } from "@/lib/utils"

export function TextField({
  label,
  description,
  action,
  inputAction,
  ...props
}: ComponentProps<typeof Input> & {
  label: string
  description?: string
  inputAction?: ReactNode
  action?: ReactNode
}) {
  useLanguage()

  const generated = useId()
  const id = props.id ?? generated
  const input = <Input {...props} id={id} />
  const control = inputAction ? (
    <div className="input-with-action">
      {input}
      {inputAction}
    </div>
  ) : (
    input
  )
  return (
    <Field data-disabled={props.disabled}>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      {action ? (
        <div className="field-input-action">
          {control}
          {action}
        </div>
      ) : (
        control
      )}
      {description && <FieldDescription>{description}</FieldDescription>}
    </Field>
  )
}

// Keep an editable draft so clearing a number does not immediately turn into zero.
export function NumberField({
  value,
  onValueChange,
  precision = 0,
  onBlur,
  label,
  description,
  ...props
}: Omit<ComponentProps<typeof TextField>, "type" | "value" | "onChange"> & {
  value: number
  onValueChange: (value: number) => void
  precision?: number
}) {
  useLanguage()

  const [draft, setDraft] = useState<string | null>(null)
  const generated = useId()
  const id = props.id ?? generated
  const inputRef = useRef<HTMLInputElement>(null)
  const normalized = Number.isFinite(value)
    ? String(Number(value.toFixed(precision)))
    : ""
  const raw = draft ?? normalized
  const current =
    raw.trim() && Number.isFinite(Number(raw)) ? Number(raw) : null
  const unavailable = props.disabled || props.readOnly
  const adjust = (direction: number) => {
    const input = inputRef.current
    if (!input || unavailable) return
    // Native stepping preserves min/max and step-grid behavior, including empty inputs.
    if (direction > 0) input.stepUp()
    else input.stepDown()
    if (!Number.isFinite(input.valueAsNumber)) return
    const next = Number(input.valueAsNumber.toFixed(precision))
    setDraft(String(next))
    onValueChange(next)
  }
  return (
    <Field data-disabled={props.disabled}>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      <InputGroup className="number-stepper">
        <InputGroupInput
          {...props}
          id={id}
          ref={inputRef}
          type="number"
          step={props.step ?? 1}
          value={raw}
          onChange={(event) => {
            const next = event.target.value
            setDraft(next)
            if (next.trim() && Number.isFinite(Number(next)))
              onValueChange(Number(next))
          }}
          onBlur={(event) => {
            const next = event.target.value
            if (next.trim() && Number.isFinite(Number(next))) {
              onValueChange(Number(Number(next).toFixed(precision)))
              setDraft(null)
            }
            onBlur?.(event)
          }}
        />
        <InputGroupAddon align="inline-end" className="number-stepper-actions">
          <InputGroupButton
            size="icon-sm"
            aria-label={t("增加{0}", [label])}
            aria-controls={id}
            disabled={
              unavailable ||
              (current !== null &&
                props.max !== undefined &&
                current >= Number(props.max))
            }
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => adjust(1)}
          >
            <ChevronUp aria-hidden="true" />
          </InputGroupButton>
          <InputGroupButton
            size="icon-sm"
            aria-label={t("减少{0}", [label])}
            aria-controls={id}
            disabled={
              unavailable ||
              (current !== null &&
                props.min !== undefined &&
                current <= Number(props.min))
            }
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => adjust(-1)}
          >
            <ChevronDown aria-hidden="true" />
          </InputGroupButton>
        </InputGroupAddon>
      </InputGroup>
      {description && <FieldDescription>{description}</FieldDescription>}
    </Field>
  )
}

export function ChoiceField({
  label,
  value,
  options,
  onChange,
  description,
  disabled,
  wrapOptions = false,
  action,
}: {
  label: string
  value: string
  options: { value: string; label: string }[]
  onChange: (value: string) => void
  description?: string
  disabled?: boolean
  wrapOptions?: boolean
  action?: ReactNode
}) {
  useLanguage()

  const id = useId()
  const control = (
    <Select value={value} onValueChange={onChange} disabled={disabled}>
      <SelectTrigger id={id} className="w-full">
        <SelectValue>
          {options.find((option) => option.value === value)?.label}
        </SelectValue>
      </SelectTrigger>
      <SelectContent
        position={wrapOptions ? "popper" : undefined}
        className={cn(wrapOptions && "wrapped-choice-options")}
      >
        <SelectGroup>
          {options.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.label}
            </SelectItem>
          ))}
        </SelectGroup>
      </SelectContent>
    </Select>
  )
  return (
    <Field
      data-disabled={disabled}
      className={cn(wrapOptions && "wrapped-choice")}
    >
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      {action ? (
        <div className="field-choice-action">
          {control}
          {action}
        </div>
      ) : (
        control
      )}
      {description && <FieldDescription>{description}</FieldDescription>}
    </Field>
  )
}

export function Preference({
  label,
  description,
  checked,
  onChange,
  disabled,
}: {
  label: string
  description?: string
  checked: boolean
  onChange: (value: boolean) => void
  disabled?: boolean
}) {
  useLanguage()

  const id = useId()
  return (
    <div className="preference-row">
      <div className="preference-copy">
        <label htmlFor={id}>{label}</label>
        {description && <p>{description}</p>}
      </div>
      <Switch
        id={id}
        checked={checked}
        onCheckedChange={onChange}
        disabled={disabled}
      />
    </div>
  )
}

export function BusyButton({
  busy,
  children,
  disabled,
  ...props
}: ComponentProps<typeof Button> & { busy?: boolean; children: ReactNode }) {
  useLanguage()

  return (
    <Button
      {...props}
      disabled={disabled || busy}
      aria-busy={Boolean(busy)}
      className={`busy-button ${props.className || ""}`}
    >
      <span className="busy-button-content" data-busy={Boolean(busy)}>
        {children}
      </span>
      {busy && (
        <LoaderCircle
          className="busy-button-spinner animate-spin"
          aria-hidden="true"
        />
      )}
    </Button>
  )
}
