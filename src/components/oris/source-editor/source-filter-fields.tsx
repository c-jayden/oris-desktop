// Shared source keyword, VIP sender, muted sender and quiet-bypass fields.
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { Preference, TextField } from "../form-controls"
import { FieldGroup } from "@/components/ui/field"
import type { SourceKind } from "@/lib/api"

export function SourceFilterFields({
  kind,
  debounce,
  mailbox,
  onMailboxChange,
  includeKeywords,
  onIncludeKeywordsChange,
  excludeKeywords,
  onExcludeKeywordsChange,
  vipSenders,
  onVipSendersChange,
  mutedSenders,
  onMutedSendersChange,
  urgentKeywords,
  onUrgentKeywordsChange,
  vipBypassQuiet,
  onVipBypassQuietChange,
}: {
  kind: SourceKind
  debounce: boolean
  mailbox: string
  onMailboxChange: (value: string) => void
  includeKeywords: string
  onIncludeKeywordsChange: (value: string) => void
  excludeKeywords: string
  onExcludeKeywordsChange: (value: string) => void
  vipSenders: string
  onVipSendersChange: (value: string) => void
  mutedSenders: string
  onMutedSendersChange: (value: string) => void
  urgentKeywords: string
  onUrgentKeywordsChange: (value: string) => void
  vipBypassQuiet: boolean
  onVipBypassQuietChange: (value: boolean) => void
}) {
  useLanguage()
  return (
    <FieldGroup>
      {kind === "mail" && (
        <TextField
          label={t("接收文件夹")}
          value={mailbox}
          onChange={(event) => onMailboxChange(event.target.value)}
          required
          description={t(
            "支持监控多个文件夹，用逗号分隔（例如 INBOX, Work），最多 10 个。"
          )}
        />
      )}
      <div className="form-columns">
        <TextField
          label={t("只接收包含这些词的消息")}
          value={includeKeywords}
          onChange={(event) => onIncludeKeywordsChange(event.target.value)}
          placeholder={t("留空接收全部")}
          description={t("逗号分隔，命中任意一个即可")}
        />
        <TextField
          label={t("忽略包含这些词的消息")}
          value={excludeKeywords}
          onChange={(event) => onExcludeKeywordsChange(event.target.value)}
          placeholder={t("例如：促销，验证码")}
          description={t("忽略规则优先；原文保留为过滤记录")}
        />
      </div>
      <div className="form-columns">
        <TextField
          label={t("VIP 发送方（优先播报）")}
          value={vipSenders}
          onChange={(event) => onVipSendersChange(event.target.value)}
          placeholder={t("例如：boss@corp.com，张三")}
          description={t("命中发件人或标题时提升为紧急并跳过合并等待。")}
        />
        <TextField
          label={t("静音发送方（静默过滤）")}
          value={mutedSenders}
          onChange={(event) => onMutedSendersChange(event.target.value)}
          placeholder={t("例如：noreply@，广告群")}
          description={t("本地直接静默过滤，不消耗 AI 摘要与语音额度。")}
        />
      </div>
      <TextField
        label={t("紧急关键词（选填）")}
        value={urgentKeywords}
        onChange={(event) => onUrgentKeywordsChange(event.target.value)}
        placeholder={t("例如：部署失败，服务中断")}
        description={
          debounce
            ? t("命中后优先播报合并结果；仍遵守过滤和播报规则。")
            : t(
                "逗号分隔，命中后立即入队，不打断当前播放；仍遵守过滤、在场与勿扰规则。"
              )
        }
      />
      <Preference
        label={t("VIP 与紧急消息允许穿透定时勿扰")}
        description={t(
          "仅穿透定时勿扰时段；锁屏、离座、手动静音或系统静音时仍不会播报。"
        )}
        checked={vipBypassQuiet}
        onChange={onVipBypassQuietChange}
      />
    </FieldGroup>
  )
}
