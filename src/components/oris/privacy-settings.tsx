import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Show permission status, history access protection and retention or clearing controls.
import { BusyButton, ChoiceField } from "@/components/oris/form-controls"
import { HistoryLockSettings } from "@/components/oris/history-lock-settings"
import { PermissionList } from "@/components/oris/permission-gate"
import { Alert, AlertDescription } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { FieldGroup } from "@/components/ui/field"
import { Separator } from "@/components/ui/separator"
import { api } from "@/lib/api"
import { usePermissions } from "@/lib/permissions"
import { useWorkspace } from "@/lib/workspace"
import { Trash2 } from "lucide-react"
import { useState } from "react"

export function PrivacySettings() {
  useLanguage()

  const { snapshot, pending, confirm, saveSettings, perform } = useWorkspace()
  const { error } = usePermissions()
  const [days, setDays] = useState(snapshot.settings.retention_days)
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
      <PermissionList
        platform={
          typeof snapshot.capabilities?.platform === "string"
            ? snapshot.capabilities.platform
            : undefined
        }
      />
      <Separator className="form-separator" />
      <HistoryLockSettings />
      <Separator className="form-separator" />
      {snapshot.configuration && (
        <>
          <h3 className="section-heading">{t("配置与诊断文件")}</h3>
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
          <Separator className="form-separator" />
        </>
      )}
      <h3 className="section-heading">{t("本地消息保留")}</h3>
      <form
        className="mt-4"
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
      </form>
    </>
  )
}
