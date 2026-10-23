import { useLanguage } from "@/lib/use-language"
// Show queued messages, their original text, and actions for one selected job.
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

// Show the selected job and explicit playback controls.
