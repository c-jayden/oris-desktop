// Expose SMS collection status, source controls and the permissions needed to read messages.
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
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
import { SmsTopicEditor } from "./sms-topic-editor"
import { BusyButton, Preference } from "@/components/oris/form-controls"

export function SmsSettings({ onConfigureAI }: { onConfigureAI?: () => void }) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const source = snapshot.sources.find((item) => item.kind === "sms")
  const access = snapshot.diagnostics.sms ?? {}
  const [topicsBusy, setTopicsBusy] = useState(false)
  const notifications = snapshot.sources.filter(
    (item) =>
      item.kind === "notification" &&
      item.enabled &&
      item.config.bundle_id === "com.apple.MobileSMS"
  )
  const unsupported = snapshot.capabilities?.platform === "windows"
  const hasAI = summaryReadiness(snapshot).ready
  const state = smsAccessPresentation(
    access,
    unsupported,
    Boolean(source?.enabled && hasAI)
  )
  const help = (
    <InfoSheet
      title={t("短信接入说明")}
      description={t("同步、筛选规则与兼容范围。")}
      trigger={
        <Button variant="ghost" size="sm">
          {t("接入说明与兼容性")}
        </Button>
      }
    >
      <section>
        <h3 className="section-heading">{t("连接 iPhone 短信")}</h3>
        <p className="form-hint">
          {t(
            "使用同一 Apple 账户，在 iPhone 开启短信转发或 iCloud 信息同步。请先确认短信能在 Mac「信息」中出现。读取权限可用不代表同步已完成。"
          )}
        </p>
      </section>
      <section>
        <h3 className="section-heading">{t("筛选与隐私")}</h3>
        <p className="form-hint">
          {t(
            "忽略与所填主题直接相关的服务短信，不因偶然提及某个词就忽略。发送标识或原文署名与标签完全一致时直接忽略，其余由 AI 判断。被忽略或识别失败的短信不播报、不弹码、不复制，也不会自动重放。"
          )}
        </p>
      </section>
      <section>
        <h3 className="section-heading">{t("读取范围与兼容性")}</h3>
        <p className="form-hint">
          {t(
            "启用后只接收新短信，不处理已有记录或较早的同步回填。支持服务字段为 SMS 或 RCS 的文本及兼容的富文本正文；SMS 字段可能包含彩信文字，附件及未知富文本格式会跳过并计数。验证码自动复制限最近 5 分钟，普通服务事项不受这项时限影响。私人 iMessage 不纳入，其他私人聊天候选默认跳过。"
          )}
        </p>
        <p className="form-hint">
          {t(
            "短号、字母型发送者 ID 或带原文品牌签名的服务候选会交给已配置的 AI 分类。验证码只进入右上角浮窗；有用的服务事项进入播报队列，遵守静音、勿扰和会议保护。号码、发送者 ID 与品牌签名仅作为原文来源，不代表已验证身份。"
          )}
        </p>
        <p className="form-hint">
          {t(
            "本功能读取 macOS 的本地信息存储，并非 Apple 官方短信读取 API。系统版本、权限或存储格式变化可能导致不可用；读取权限通过不等于短信转发已验证。"
          )}
        </p>
      </section>
      {access.counts && typeof access.counts === "object" ? (
        <p className="form-hint">
          {t("本来源累计：已过滤")}
          {Number(
            (access.counts as Record<string, unknown>).excluded || 0
          )}{" "}
          {t("· 已分类")}
          {Number(
            (access.counts as Record<string, unknown>).classified || 0
          )}{" "}
          {t("· 不支持格式")}
          {Number(
            (access.counts as Record<string, unknown>).unsupported || 0
          )}{" "}
          {t("· 分类未完成")}
          {Number((access.counts as Record<string, unknown>).failed || 0)}
        </p>
      ) : null}
    </InfoSheet>
  )
  return (
    <section className="sms-settings" aria-label={t("短信读取设置")}>
      <Alert>
        <MessageSquareText />
        <AlertTitle className="flex flex-wrap items-center gap-2">
          {state.title}
          <Badge variant="secondary">
            {source?.enabled ? t("接收已开启") : t("接收已关闭")}
          </Badge>
        </AlertTitle>
        <AlertDescription>
          <p role="status">{state.detail}</p>
        </AlertDescription>
        {state.authorize && (
          <BusyButton
            className="connection-card-action"
            variant="outline"
            size="sm"
            busy={pending.has("sms-permission")}
            onClick={() =>
              void perform("sms-permission", () =>
                api.presence("open_full_disk_settings")
              )
            }
          >
            {t("打开系统设置")}
          </BusyButton>
        )}
      </Alert>
      <div className="my-4 flex flex-col gap-4">
        {!source ? (
          <div className="sms-source-actions">
            <BusyButton
              className="self-start"
              variant="outline"
              disabled={unsupported}
              busy={pending.has("sms-add")}
              onClick={() =>
                void perform(
                  "sms-add",
                  () => api.createSource(t("短信"), "sms"),
                  t("短信来源已添加，尚未启用")
                )
              }
            >
              {t("添加短信来源")}
            </BusyButton>
            {help}
          </div>
        ) : (
          <>
            <Preference
              label={t("接收新的服务短信")}
              description={t(
                "验证码仅弹窗，重要事项播报；服务短信候选会交给已配置的 AI 分类。"
              )}
              checked={source.enabled}
              disabled={topicsBusy || pending.has("sms-enable")}
              onChange={(enabled) =>
                void perform("sms-enable", () =>
                  api.saveSource({ ...source, enabled })
                )
              }
            />
            <SmsTopicEditor
              key={source.id}
              source={source}
              onBusyChange={setTopicsBusy}
            />
            <div className="flex justify-end">{help}</div>
          </>
        )}

        {Number(
          (access.counts as Record<string, unknown> | undefined)?.failed || 0
        ) > 0 && (
          <Alert>
            <ShieldAlert />
            <AlertTitle>{t("短信识别记录")}</AlertTitle>
            <AlertDescription>
              {t("累计")}
              {Number((access.counts as Record<string, unknown>).failed)}{" "}
              {t(
                "条历史识别失败，保留计数且不补播旧短信。若新短信继续失败，请查看下方原因或检查 AI 配置。"
              )}
              {typeof (access.counts as Record<string, unknown>)
                .last_failure === "string" && (
                <span className="mt-2 block">
                  {t(
                    String(
                      (access.counts as Record<string, unknown>).last_failure
                    )
                  )}
                </span>
              )}
            </AlertDescription>
          </Alert>
        )}
        {!hasAI && (
          <Alert>
            <ShieldAlert />
            <AlertTitle>{t("尚未配置分类 AI")}</AlertTitle>
            <AlertDescription>
              {t("配置 AI 摘要后，才能按主题过滤、识别验证码和整理服务通知。")}
            </AlertDescription>
            {onConfigureAI && (
              <Button
                variant="outline"
                size="sm"
                className="connection-card-action"
                onClick={onConfigureAI}
              >
                {t("配置 AI 摘要")}
              </Button>
            )}
          </Alert>
        )}
      </div>
      {notifications.length > 0 && (
        <Alert className="mb-5">
          <ShieldAlert />
          <AlertTitle>{t("「信息」系统通知也已选择")}</AlertTitle>
          <AlertDescription>
            <p>
              {t(
                "若同时开启系统通知采集，两个来源不能可靠关联同一条消息，可能重复提醒。ORIS 不会按相似文本误删消息；建议只保留短信来源。"
              )}
            </p>
          </AlertDescription>
          <BusyButton
            className="connection-card-action"
            variant="outline"
            size="sm"
            busy={pending.has("sms-notification-conflict")}
            onClick={() =>
              void perform(
                "sms-notification-conflict",
                async () => {
                  for (const item of notifications)
                    await api.saveSource({ ...item, enabled: false })
                },
                t("已停用信息系统通知来源")
              )
            }
          >
            {t("停用信息系统通知来源")}
          </BusyButton>
        </Alert>
      )}
    </section>
  )
}
