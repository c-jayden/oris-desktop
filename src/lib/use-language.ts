import { useSyncExternalStore } from "react"
import { getLanguage, subscribeLanguage } from "./i18n"
// Updating text must not remount forms or discard their local drafts.
export function useLanguage() {
  return useSyncExternalStore(subscribeLanguage, getLanguage, getLanguage)
}
