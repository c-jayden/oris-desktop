import { useLanguage } from "@/lib/use-language"
// Choose a source-type icon from the current workspace source configuration.
import { useWorkspace } from "@/lib/workspace"
import { Mail, MessageSquareText, Radio, Webhook } from "lucide-react"

export function SourceIcon({ sourceId }: { sourceId: string }) {
  useLanguage()

  const { snapshot } = useWorkspace()
  const kind = snapshot.sources.find((source) => source.id === sourceId)?.kind
  return kind === "sms" ? (
    <MessageSquareText />
  ) : kind === "mail" ? (
    <Mail />
  ) : kind === "notification" ? (
    <Radio />
  ) : (
    <Webhook />
  )
}
