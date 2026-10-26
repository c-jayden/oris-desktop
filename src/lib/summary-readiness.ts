// Describe missing AI configuration, preferring the readiness report supplied by the Service.
import { t } from "@/lib/i18n"
import type { Snapshot } from "./api"
export function summaryReadiness(snapshot: Snapshot) {
  if (snapshot.summary_readiness) return snapshot.summary_readiness
  const missing: string[] = []
  try {
    const url = new URL(snapshot.settings.summary.base_url)
    if (!["http:", "https:"].includes(url.protocol) || !url.hostname)
      missing.push("service")
  } catch {
    missing.push("service")
  }
  if (!snapshot.settings.summary.model.trim()) missing.push("model")
  if (!snapshot.secret_status.summary) missing.push("key")
  return { ready: missing.length === 0, missing }
}
export const summaryMissingLabel = (missing: string[]) =>
  missing
    .map(
      (key) =>
        ({ service: t("有效服务地址"), model: t("模型"), key: t("可用密钥") })[
          key
        ] || t("摘要配置")
    )
    .join("、")
