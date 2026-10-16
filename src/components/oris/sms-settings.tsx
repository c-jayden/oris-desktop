import { useState } from "react"
import { MessageSquareText, ShieldAlert } from "lucide-react"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { InfoSheet } from "./info-sheet"
import { Button } from "@/components/ui/button"
import { summaryReadiness } from "@/lib/summary-readiness"
import { smsAccessPresentation } from "@/lib/sms-access"
import { BusyButton, Preference, TextField } from "@/components/oris/form-controls"

export function SmsSettings({ onConfigureAI }: { onConfigureAI?: () => void }) {
  const { snapshot, perform, pending } = useWorkspace()
  const source = snapshot.sources.find((item) => item.kind === "sms")
  const access = snapshot.diagnostics.sms ?? {}
  const savedWords = Array.isArray(source?.config.exclude_keywords) ? source.config.exclude_keywords.join("，") : ""
  const [draft, setDraft] = useState<{ base: string; value: string } | null>(null)
  const words = draft?.base === savedWords ? draft.value : savedWords
  const notifications = snapshot.sources.filter((item) => item.kind === "notification" && item.enabled && item.config.bundle_id === "com.apple.MobileSMS")
  const unsupported = snapshot.capabilities?.platform === "windows"
  const hasAI = summaryReadiness(snapshot).ready
  const state = smsAccessPresentation(access, unsupported, Boolean(source?.enabled && hasAI))
  const help = <InfoSheet title="短信接入说明" description="同步、筛选规则与兼容范围。" trigger={<Button variant="ghost" size="sm">接入说明与兼容性</Button>}>
      <section><h3 className="section-heading">连接 iPhone 短信</h3><p className="form-hint">使用同一 Apple 账户，在 iPhone 开启短信转发或 iCloud 信息同步。请先确认短信能在 Mac「信息」中出现。读取权限可用不代表同步已完成。</p></section>
      <section><h3 className="section-heading">筛选与隐私</h3><p className="form-hint">排除词匹配正文、发送号码或 ID 及原文签名，英文字母不区分大小写。任一词命中后，不送 AI、不播报、不弹码、不复制。启用后，服务短信候选交给已配置的 AI 分类；验证码只弹窗，不受语音静音或会议保护影响。</p></section>
      <section><h3 className="section-heading">读取范围与兼容性</h3><p className="form-hint">启用后只接收新短信，不处理已有记录或较早的同步回填。支持服务字段为 SMS 或 RCS 的文本及兼容的富文本正文；SMS 字段可能包含彩信文字，附件及未知富文本格式会跳过并计数。验证码自动复制限最近 5 分钟，普通服务事项不受这项时限影响。私人 iMessage 不纳入，其他私人聊天候选默认跳过。</p><p className="form-hint">短号、字母型发送者 ID 或带原文品牌签名的服务候选会交给已配置的 AI 分类。验证码只进入右上角浮窗；有用的服务事项进入播报队列，遵守静音、勿扰和会议保护。号码、发送者 ID 与品牌签名仅作为原文来源，不代表已验证身份。</p><p className="form-hint">本功能读取 macOS 的本地信息存储，并非 Apple 官方短信读取 API。系统版本、权限或存储格式变化可能导致不可用；读取权限通过不等于短信转发已验证。</p></section>
            {access.counts && typeof access.counts === "object" ? <p className="form-hint">本来源累计：已过滤 {Number((access.counts as Record<string, unknown>).excluded || 0)} · 已分类 {Number((access.counts as Record<string, unknown>).classified || 0)} · 不支持格式 {Number((access.counts as Record<string, unknown>).unsupported || 0)} · 分类未完成 {Number((access.counts as Record<string, unknown>).failed || 0)}</p> : null}
    </InfoSheet>
  return <section className="sms-settings" aria-label="短信读取设置">
    <Alert>
      <MessageSquareText />
      <AlertTitle className="flex flex-wrap items-center gap-2">{state.title}<Badge variant="secondary">{source?.enabled ? "接收已开启" : "接收已关闭"}</Badge></AlertTitle>
      <AlertDescription><p role="status">{state.detail}</p>
        {state.authorize && <BusyButton className="mt-3" variant="outline" size="sm" busy={pending.has("sms-permission")} onClick={() => void perform("sms-permission", () => api.presence("open_full_disk_settings"))}>打开系统设置</BusyButton>}
      </AlertDescription>
    </Alert>
    <div className="my-4 flex flex-col gap-4">
      {!source ? <BusyButton className="self-start" variant="outline" disabled={unsupported} busy={pending.has("sms-add")} onClick={() => void perform("sms-add", () => api.createSource("短信", "sms"), "短信来源已添加，尚未启用")}>添加短信来源</BusyButton> : <>
        <Preference label="接收新的服务短信" description="验证码仅弹窗，重要事项播报；服务短信候选会交给已配置的 AI 分类。" checked={source.enabled} disabled={pending.has("sms-enable")} onChange={(enabled) => void perform("sms-enable", () => api.saveSource({ ...source, enabled }))} />
        <TextField label="忽略包含这些词的短信" value={words} onChange={(event) => setDraft({ base: savedWords, value: event.target.value })} placeholder="例如：退订，账户逾期" description="逗号分隔，任一词命中即忽略。留空不排除任何词。" />
        <div className="flex flex-wrap items-center justify-between gap-3"><BusyButton variant="outline" busy={pending.has("sms-filter")} disabled={words === savedWords} onClick={() => void perform("sms-filter", () => api.saveSource({ ...source, config: { ...source.config, exclude_keywords: words.split(/[,，\n]/).map((word) => word.trim()).filter(Boolean) } }), "短信排除词已保存")}>保存排除词</BusyButton>{help}</div>
      </>}

      {!source && help}
      {!hasAI && <Alert><ShieldAlert /><AlertTitle>尚未配置分类 AI</AlertTitle><AlertDescription>配置 AI 摘要后，才能识别验证码和整理服务通知。{onConfigureAI && <Button variant="outline" size="sm" className="mt-3" onClick={onConfigureAI}>配置 AI 摘要</Button>}</AlertDescription></Alert>}

    </div>
    {notifications.length > 0 && <Alert className="mb-5"><ShieldAlert /><AlertTitle>「信息」系统通知也已选择</AlertTitle><AlertDescription><p>若同时开启系统通知采集，两个来源不能可靠关联同一条消息，可能重复提醒。ORIS 不会按相似文本误删消息；建议只保留短信来源。</p><BusyButton className="mt-3" variant="outline" size="sm" busy={pending.has("sms-notification-conflict")} onClick={() => void perform("sms-notification-conflict", async () => { for (const item of notifications) await api.saveSource({ ...item, enabled: false }) }, "已停用信息系统通知来源")}>停用信息系统通知来源</BusyButton></AlertDescription></Alert>}

  </section>
}
