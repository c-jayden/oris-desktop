import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Settings forms send small changes to Rust. Secret values are handled separately.
import { BusyButton, TextField } from "@/components/oris/form-controls"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { FieldGroup } from "@/components/ui/field"
import { Separator } from "@/components/ui/separator"
import { api } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { LockKeyhole } from "lucide-react"
import { useRef, useState } from "react"

// Show where a secret comes from without loading its saved value into the form.
function SecretField({
  name,
  value,
  onChange,
}: {
  name: "minimax" | "summary"
  value: string
  onChange: (value: string) => void
}) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const configured = snapshot.secret_status[name]
  const origin = snapshot.secret_origins?.[name]
  return (
    <div className="flex flex-col gap-3">
      <TextField
        label="API Key"
        value={value}
        onChange={(event) => onChange(event.target.value)}
        disabled={origin === "env" || origin === "process_env"}
        type="password"
        autoComplete="new-password"
        placeholder={
          origin === "unavailable" || origin === "legacy_pending"
            ? t("已保存的密钥暂不可读，请恢复访问")
            : configured
              ? t("已配置，留空保留现有密钥")
              : t("粘贴 API Key")
        }
        description={
          origin === "env" || origin === "process_env"
            ? t("由外部配置管理，请修改配置后重启。")
            : undefined
        }
      />
      {(origin === "unavailable" || origin === "legacy_pending") && (
        <div className="flex flex-wrap items-center gap-2">
          <span className="form-hint">
            {t("现有密钥暂不可读，无需重新填写。")}
          </span>
          <BusyButton
            type="button"
            variant="outline"
            size="sm"
            busy={pending.has(`secret:${name}`)}
            onClick={() =>
              void perform(
                `secret:${name}`,
                () => api.authorizeSecret(name),
                snapshot.configuration
                  ? t("旧密钥已迁移")
                  : t("系统凭据库访问已恢复")
              )
            }
          >
            {snapshot.configuration ? t("迁移旧密钥") : t("恢复系统凭据库访问")}
          </BusyButton>
        </div>
      )}
    </div>
  )
}

// Configure the AI used for summaries separately from the speech service.
export function SummarySettings() {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const [settings, setSettings] = useState(snapshot.settings.summary)
  const [draftRevision, setDraftRevision] = useState(snapshot.settings_revision)
  const [secret, setSecret] = useState("")
  const secretRevision = useRef(snapshot.secret_revisions?.summary ?? 0)
  return (
    <section
      id="summary-settings-target"
      className="connection-settings-target"
      tabIndex={-1}
      aria-label={t("AI摘要设置")}
    >
      <h2 className="section-heading">{t("先整理，再告诉你")}</h2>
      <p className="section-description">{t("连接兼容 OpenAI 的服务。")}</p>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          void perform(
            "summary-save",
            async () => {
              await (draftRevision === undefined
                ? api.settings({ summary: settings })
                : api.settings({ summary: settings }, draftRevision))
              setDraftRevision((revision) =>
                revision === undefined ? revision : revision + 1
              )
              if (secret.trim()) {
                const expected = secretRevision.current
                const result = await api.secret("summary", secret, expected)
                if (result && secretRevision.current === expected)
                  secretRevision.current = result.revision
              }
            },
            t("摘要设置已保存")
          ).then((ok) => {
            if (ok) setSecret("")
          })
        }}
      >
        <FieldGroup>
          <TextField
            label={t("服务地址")}
            value={settings.base_url}
            onChange={(event) =>
              setSettings({ ...settings, base_url: event.target.value })
            }
            type="url"
            required
            spellCheck={false}
            description={t("通常以 /v1 结尾。")}
          />
          <TextField
            label={t("模型")}
            value={settings.model}
            onChange={(event) =>
              setSettings({ ...settings, model: event.target.value })
            }
            placeholder={t("填写服务商提供的模型 ID")}
            required
            spellCheck={false}
          />
          <SecretField
            name="summary"
            value={secret}
            onChange={(value) => {
              if (!secret)
                secretRevision.current = Math.max(
                  secretRevision.current,
                  snapshot.secret_revisions?.summary ?? 0
                )
              setSecret(value)
            }}
          />
        </FieldGroup>
        <div className="form-footer">
          <BusyButton type="submit" busy={pending.has("summary-save")}>
            {t("保存设置")}
          </BusyButton>
          <BusyButton
            type="button"
            variant="outline"
            busy={pending.has("test-summary")}
            tooltip={t("测试已保存的配置")}
            disabled={
              !snapshot.secret_status.summary ||
              !snapshot.settings.summary.model
            }
            onClick={() => {
              void perform(
                "test-summary",
                () => api.test("summary"),
                t("配置测试成功")
              )
            }}
          >
            {t("测试配置")}
          </BusyButton>
        </div>
      </form>
      <Separator className="form-separator" />
      <Alert>
        <LockKeyhole />
        <AlertTitle>{t("AI 数据使用")}</AlertTitle>
        <AlertDescription>
          {t(
            "启用的消息摘要、邮件分类和服务短信识别会发送到此服务。识别失败时，验证码不会自动复制。"
          )}
        </AlertDescription>
      </Alert>
    </section>
  )
}

// Choose a speaking mode and share one idle timer between activity and camera assistance.
