import { useState } from "react"
import { MessageSquareText, ShieldAlert } from "lucide-react"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { BusyButton, Preference, TextField } from "@/components/oris/form-controls"

export function SmsSettings() {
  const { snapshot, perform, pending } = useWorkspace()
  const source = snapshot.sources.find((item) => item.kind === "sms")
  const access = snapshot.diagnostics.sms ?? {}
  const savedWords = Array.isArray(source?.config.exclude_keywords) ? source.config.exclude_keywords.join("，") : ""
  const [draft, setDraft] = useState<{ base: string; value: string } | null>(null)
  const words = draft?.base === savedWords ? draft.value : savedWords
  const notifications = snapshot.sources.filter((item) => item.kind === "notification" && item.enabled && item.config.bundle_id === "com.apple.MobileSMS")
  const unsupported = snapshot.capabilities?.platform === "windows"
  const hasAI = snapshot.secret_status.summary && Boolean(snapshot.settings.summary.model.trim())
  return <section className="sms-settings" aria-label="短信读取设置">
    <Alert>
      <MessageSquareText />
      <AlertTitle className="flex flex-wrap items-center gap-2">{String(source?.enabled && access.status === "watching" ? "正在等待新短信" : "短信读取状态")}<Badge variant={access.status === "watching" ? "success" : "secondary"}>{source?.enabled ? "来源已启用" : "来源未启用"}</Badge></AlertTitle>
      <AlertDescription><p role="status">{unsupported ? "短信来源目前仅支持 macOS。" : String(access.message || "尚未检查。检查仅读取存储结构，不读取短信正文。")}</p>
        <div className="mt-3 flex flex-wrap gap-2">
          <BusyButton variant="outline" size="sm" busy={pending.has("sms-check")} disabled={unsupported} onClick={() => void perform("sms-check", () => api.recheckSms())}>检查读取权限</BusyButton>
          <BusyButton variant="outline" size="sm" busy={pending.has("sms-permission")} disabled={unsupported} onClick={() => void perform("sms-permission", () => api.presence("open_full_disk_settings"))}>打开完整磁盘访问</BusyButton>
        </div>
      </AlertDescription>
    </Alert>
    <div className="my-6 flex flex-col gap-4">
      <h3 className="section-heading mb-0">只接收新的服务短信</h3>
      <p className="form-hint">先让 iPhone 的短信通过同一 Apple 账户和短信转发或 iCloud 信息同步到 Mac「信息」，再在系统设置中允许已安装的 ORIS 完整磁盘访问，重新打开 ORIS 后检查。</p>

      {!source ? <BusyButton className="self-start" variant="outline" disabled={unsupported} busy={pending.has("sms-add")} onClick={() => void perform("sms-add", () => api.createSource("短信", "sms"), "短信来源已添加，尚未启用")}>添加短信来源</BusyButton> : <>
        <Preference label="接收新的服务短信" description="只读，不发送、不标记已读。关闭后停止采集；再次开启后，只接收之后的新短信。" checked={source.enabled} disabled={pending.has("sms-enable")} onChange={(enabled) => void perform("sms-enable", () => api.saveSource({ ...source, enabled }))} />
        <TextField label="忽略包含这些词的短信" value={words} onChange={(event) => setDraft({ base: savedWords, value: event.target.value })} placeholder="例如：退订，账户逾期（默认不排除任何词）" description="用逗号分隔。匹配短信正文、发送号码或 ID 及正文签名，英文字母不区分大小写；任一词命中就忽略，不发送给 AI、不播报、不弹码、不复制。" />
        <BusyButton className="self-start" variant="outline" busy={pending.has("sms-filter")} disabled={words === savedWords} onClick={() => void perform("sms-filter", () => api.saveSource({ ...source, config: { ...source.config, exclude_keywords: words.split(/[,，\n]/).map((word) => word.trim()).filter(Boolean) } }), "短信排除词已保存")}>保存排除词</BusyButton>
      </>}
      <p className="form-hint">启用后，服务短信候选会交给已配置的 AI 分类。验证码只弹窗，不受语音静音或会议保护影响；重要服务事项进入播报队列，仍遵守全部语音保护。</p>
      {!hasAI && <Alert><ShieldAlert /><AlertTitle>尚未配置分类 AI</AlertTitle><AlertDescription>请先在声音设置中配置 AI 服务、模型和密钥。未完成分类的短信不会按原文播报或自动复制。</AlertDescription></Alert>}
      {access.counts && typeof access.counts === "object" ? <p className="form-hint">本来源累计：已过滤 {Number((access.counts as Record<string, unknown>).excluded || 0)} · 已分类 {Number((access.counts as Record<string, unknown>).classified || 0)} · 不支持格式 {Number((access.counts as Record<string, unknown>).unsupported || 0)} · 分类未完成 {Number((access.counts as Record<string, unknown>).failed || 0)}</p> : null}
    </div>
    {notifications.length > 0 && <Alert className="mb-5"><ShieldAlert /><AlertTitle>「信息」系统通知也已选择</AlertTitle><AlertDescription><p>若同时开启系统通知采集，两个来源不能可靠关联同一条消息，可能重复提醒。ORIS 不会按相似文本误删消息；建议只保留短信来源。</p><BusyButton className="mt-3" variant="outline" size="sm" busy={pending.has("sms-notification-conflict")} onClick={() => void perform("sms-notification-conflict", async () => { for (const item of notifications) await api.saveSource({ ...item, enabled: false }) }, "已停用信息系统通知来源")}>停用信息系统通知来源</BusyButton></AlertDescription></Alert>}
    <details className="mt-4 text-sm"><summary className="cursor-pointer py-2 text-foreground">读取范围与兼容性</summary><div className="mt-2 flex flex-col gap-3"><p className="form-hint">启用后只接收新短信，不处理已有记录或较早的同步回填。支持服务字段为 SMS 或 RCS 的文本及兼容的富文本正文；SMS 字段可能包含彩信文字，附件及未知富文本格式会跳过并计数。验证码自动复制限最近 5 分钟，普通服务事项不受这项时限影响。私人 iMessage 不纳入，其他私人聊天候选默认跳过。</p><p className="form-hint">短号、字母型发送者 ID 或带原文品牌签名的服务候选会交给已配置的 AI 分类。验证码只进入右上角浮窗；有用的服务事项进入播报队列，遵守静音、勿扰和会议保护。号码、发送者 ID 与品牌签名仅作为原文来源，不代表已验证身份。</p><p className="form-hint">本功能读取 macOS 的本地信息存储，并非 Apple 官方短信读取 API。系统版本、权限或存储格式变化可能导致不可用；读取权限通过不等于短信转发已验证。</p></div></details>
  </section>
}
