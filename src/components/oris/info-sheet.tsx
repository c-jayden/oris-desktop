// Present contextual help in a shared side sheet rather than adding it to every form.
import type { ReactElement, ReactNode } from "react"
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@/components/ui/sheet"

// One shared reading surface; forms and destructive confirmations keep their own workflows.
export function InfoSheet({
  trigger,
  title,
  description,
  children,
}: {
  trigger: ReactElement
  title: string
  description: string
  children: ReactNode
}) {
  return (
    <Sheet>
      <SheetTrigger asChild>{trigger}</SheetTrigger>
      <SheetContent className="info-sheet">
        <SheetHeader>
          <SheetTitle>{title}</SheetTitle>
          <SheetDescription>{description}</SheetDescription>
        </SheetHeader>
        <div className="info-sheet-body">{children}</div>
      </SheetContent>
    </Sheet>
  )
}
