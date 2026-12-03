import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Show permission status, history access protection, local 7-day usage stats and retention or clearing controls.
import { BusyButton, ChoiceField } from "@/components/oris/form-controls"
import { HistoryLockSettings } from "@/components/oris/history-lock-settings"
import { PermissionList } from "@/components/oris/permission-gate"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { FieldGroup } from "@/components/ui/field"
import { api } from "@/lib/api"
import { usePermissions } from "@/lib/permissions"
import { useWorkspace } from "@/lib/workspace"
import { ChevronDown, ChevronRight, Trash2 } from "lucide-react"
import { useState } from "react"

export function PrivacySettings() {
  useLanguage()

  const { snapshot, pending, confirm, saveSettings, perform } = useWorkspace()
  const { error } = usePermissions()
  const [days, setDays] = useState(snapshot.settings.retention_days)
  const [usageOpen, setUsageOpen] = useState(false)
  const usage = snapshot.usage_7d
  const totalCalls =
    (usage?.summary_requests ?? 0) +
    (usage?.tts_requests ?? 0) +
    (usage?.subtitle_only_deliveries ?? 0)

  return (
    <>
      <div className="flex items-center justify-between gap-3">
        <h2 className="section-heading">{t("访问与数据")}</h2>
      </div>
      <p className="section-description">
        {t("只需授权你使用的功能；其他功能仍可使用。")}
      </p>
      {error && (
        <Alert variant="destructive" className="mb-4">
          <AlertDescription>{systemText(error)}</AlertDescription>
        </Alert>
      )}
      <div className="settings-group-stack mt-4">
        <div className="settings-group-card">
          <PermissionList
            platform={
              typeof snapshot.capabilities?.platform === "string"
                ? snapshot.capabilities.platform
                : undefined
            }
          />
        </div>
        <div className="settings-group-card">
          <HistoryLockSettings />
        </div>
        {snapshot.configuration && (
          <div className="settings-group-card">
            <h3 className="settings-group-title">{t("配置与诊断文件")}</h3>
            <div className="form-footer">
              <Button
                variant="outline"
                onClick={() => void perform("open-config", api.openConfig)}
              >
                {t("打开配置目录")}
              </Button>
              <Button
                variant="outline"
                onClick={() => void perform("open-logs", api.openLogs)}
              >
                {t("打开日志目录")}
              </Button>
            </div>
          </div>
        )}
        <div className="settings-group-card">
          <div className="flex items-center justify-between gap-3">
            <div>
              <h3 className="settings-group-title">{t("近 7 天用量统计")}</h3>
              <p className="form-hint mt-1">
                {t("仅在本地统计调用次数与字数，不记录或上传任何消息内容。")}
              </p>
            </div>
            <Button
              type="button"
              variant="outline"
              size="sm"
              aria-expanded={usageOpen}
              onClick={() => setUsageOpen((open) => !open)}
            >
              {usageOpen ? (
                <ChevronDown data-icon="inline-start" />
              ) : (
                <ChevronRight data-icon="inline-start" />
              )}
              {usageOpen ? t("收起统计") : t("查看统计")}
            </Button>
          </div>
          {usageOpen && (
            <div className="mt-2 flex flex-col gap-3">
              {totalCalls === 0 ? (
                <p className="form-hint">{t("最近 7 天暂无调用记录。")}</p>
              ) : (
                <>
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                    <div className="rounded-md bg-muted/40 p-3">
                      <div className="text-xs text-muted-foreground">
                        {t("AI 摘要调用")}
                      </div>
                      <div className="mt-1 text-lg font-medium">
                        {t("{0} 次", [usage?.summary_requests ?? 0])}
                      </div>
                      <div className="mt-1 text-xs text-muted-foreground">
                        {t("Token：{0} 入 / {1} 出", [
                          usage?.summary_tokens_in ?? 0,
                          usage?.summary_tokens_out ?? 0,
                        ])}
                      </div>
                      {(usage?.summary_fallback_requests ?? 0) > 0 && (
                        <div className="mt-0.5 text-xs text-muted-foreground">
                          {t("其中回退模型 {0} 次", [
                            usage?.summary_fallback_requests ?? 0,
                          ])}
                        </div>
                      )}
                    </div>
                    <div className="rounded-md bg-muted/40 p-3">
                      <div className="text-xs text-muted-foreground">
                        {t("语音合成")}
                      </div>
                      <div className="mt-1 text-lg font-medium">
                        {t("{0} 次", [usage?.tts_requests ?? 0])}
                      </div>
                      <div className="mt-1 text-xs text-muted-foreground">
                        {t("约 {0} 字符", [usage?.tts_chars ?? 0])}
                      </div>
                    </div>
                    <div className="rounded-md bg-muted/40 p-3">
                      <div className="text-xs text-muted-foreground">
                        {t("纯字幕投递")}
                      </div>
                      <div className="mt-1 text-lg font-medium">
                        {t("{0} 次", [usage?.subtitle_only_deliveries ?? 0])}
                      </div>
                      <div className="mt-1 text-xs text-muted-foreground">
                        {t("欠费或静音降级显示")}
                      </div>
                    </div>
                  </div>
                  {usage && usage.providers.length > 0 && (
                    <div className="mt-1 flex flex-col gap-1.5 border-t border-border/60 pt-3">
                      <div className="text-xs font-medium text-muted-foreground">
                        {t("按服务 / 模型分布")}
                      </div>
                      {usage.providers.map((item) => (
                        <div
                          key={`${item.provider}:${item.kind}`}
                          className="flex items-center justify-between gap-2 text-xs"
                        >
                          <span className="truncate font-mono">
                            {item.provider} ({item.kind})
                          </span>
                          <span className="shrink-0 text-muted-foreground">
                            {item.tokens_in + item.tokens_out > 0
                              ? t("{0} 次 · {1} tokens", [
                                  item.requests,
                                  item.tokens_in + item.tokens_out,
                                ])
                              : t("{0} 次 · {1} 字符", [
                                  item.requests,
                                  item.input_chars,
                                ])}
                          </span>
                        </div>
                      ))}
                    </div>
                  )}
                </>
              )}
            </div>
          )}
        </div>
        <div className="settings-group-card">
          <h3 className="settings-group-title">{t("本地消息保留")}</h3>
          <form
            onSubmit={(event) => {
              event.preventDefault()
              void saveSettings({ retention_days: days }, t("保留天数已保存"))
            }}
          >
            <FieldGroup>
              <ChoiceField
                label={t("保留天数")}
                value={String(days)}
                onChange={(value) => setDays(Number(value))}
                options={[
                  ...[1, 3, 7, 14, 30, 180].map((value) => ({
                    value: String(value),
                    label: t("{0} 天", [value]),
                  })),
                  { value: "0", label: t("不限") },
                  ...(![0, 1, 3, 7, 14, 30, 180].includes(days)
                    ? [
                        {
                          value: String(days),
                          label: t("{0} 天（当前设置）", [days]),
                        },
                      ]
                    : []),
                ]}
                description={
                  days === 0
                    ? t("不自动清理消息记录。")
                    : t("定期清理超期记录；未完成和已归档的播报记录保留。")
                }
              />
            </FieldGroup>
            <div className="form-footer">
              <BusyButton type="submit" busy={pending.has("settings")}>
                {t("保存保留期限")}
              </BusyButton>
            </div>
          </form>
        </div>
        <div className="pt-1">
          <Button
            variant="destructive"
            type="button"
            onClick={() =>
              confirm({
                title: t("清空本地消息与播报记录？"),
                description: t(
                  "删除本地原文、摘要和播报记录；保留配置、凭据、本人身份及邮件去重标识。此操作无法撤销。"
                ),
                label: t("清空消息记录"),
                destructive: true,
                onConfirm: () => api.clearHistory(),
              })
            }
          >
            <Trash2 data-icon="inline-start" />
            {t("清空消息记录")}
          </Button>
        </div>
      </div>
    </>
  )
}
