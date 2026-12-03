// Pluggable TTS provider UI registry (Strategy + Registry pattern).
//
// To add a new TTS provider UI:
//   1. Implement the Rust `TtsProvider` trait in `src-tauri/src/integrations/services/speech/`.
//   2. Create `<provider>-tts-settings.tsx` rendering its configuration panel.
//   3. Register a single descriptor object inside `TTS_PROVIDERS` below.
import { t } from "@/lib/i18n"
import type { SpeechProvider } from "@/lib/api"
import type { ReactNode } from "react"
import { OpenAiTtsSettings } from "../openai-tts-settings"

export interface TtsProviderDescriptor {
  id: SpeechProvider
  label: () => string
  /** Optional custom settings panel; returns null when hosted by the built-in MiniMax form. */
  renderPanel?: () => ReactNode
}

export const TTS_PROVIDERS: readonly TtsProviderDescriptor[] = [
  {
    id: "minimax",
    label: () => "MiniMax",
  },
  {
    id: "openai",
    label: () => t("OpenAI 兼容"),
    renderPanel: () => <OpenAiTtsSettings />,
  },
]

export function getTtsProvider(id: string | undefined): TtsProviderDescriptor {
  return (
    TTS_PROVIDERS.find((provider) => provider.id === id) ?? TTS_PROVIDERS[0]
  )
}
