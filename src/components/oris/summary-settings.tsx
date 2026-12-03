import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Configure and test the AI provider while keeping credential editing separate from ordinary settings.
import {
  BusyButton,
  ChoiceField,
  Preference,
  TextField,
} from "@/components/oris/form-controls"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { FieldGroup } from "@/components/ui/field"
import { api, type SummaryStyle } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { LockKeyhole } from "lucide-react"
import { useRef, useState } from "react"

// Show where a secret comes from without loading its saved value into the form.
function SecretField({
  name,
  label = "API Key",
  value,
  onChange,
}: {
  name: "minimax" | "summary" | "summary_fallback"
  label?: string
  value: string
  onChange: (value: string) => void
}) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const configured = Boolean(snapshot.secret_status[name])
  const origin = snapshot.secret_origins?.[name]
  return (
    <div className="flex flex-col gap-3">
      <TextField
        label={label}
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

function urlOrigin(raw: string): string | null {
  try {
    const parsed = new URL(raw.trim())
    return parsed.protocol === "http:" || parsed.protocol === "https:"
      ? parsed.origin
      : null
  } catch {
    return null
  }
}

// Configure the AI used for summaries separately from the speech service.
export function SummarySettings() {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const [settings, setSettings] = useState({
    ...snapshot.settings.summary,
    style: (snapshot.settings.summary.style ?? "standard") as SummaryStyle,
    fallback_enabled: Boolean(snapshot.settings.summary.fallback_enabled),
    fallback_base_url: snapshot.settings.summary.fallback_base_url ?? "",
    fallback_model: snapshot.settings.summary.fallback_model ?? "",
    fallback_reuse_key: snapshot.settings.summary.fallback_reuse_key !== false,
  })
  const [draftRevision, setDraftRevision] = useState(snapshot.settings_revision)
  const [secret, setSecret] = useState("")
  const [fallbackSecret, setFallbackSecret] = useState("")
  const [formError, setFormError] = useState("")
  const secretRevision = useRef(snapshot.secret_revisions?.summary ?? 0)
  const fallbackSecretRevision = useRef(
    snapshot.secret_revisions?.summary_fallback ?? 0
  )
  const summaryExternalKey =
    snapshot.secret_origins?.summary === "env" ||
    snapshot.secret_origins?.summary === "process_env"
  const fallbackExternalKey =
    snapshot.secret_origins?.summary_fallback === "env" ||
    snapshot.secret_origins?.summary_fallback === "process_env"
  const savedSummaryOrigin = urlOrigin(snapshot.settings.summary.base_url)
  const draftSummaryOrigin = urlOrigin(settings.base_url)
  const summaryOriginChanged = Boolean(
    savedSummaryOrigin &&
    draftSummaryOrigin &&
    savedSummaryOrigin !== draftSummaryOrigin
  )
  const summaryOriginMismatch = Boolean(
    !summaryExternalKey &&
    snapshot.settings.summary.credential_origin &&
    savedSummaryOrigin &&
    snapshot.settings.summary.credential_origin !== savedSummaryOrigin
  )
  const effectiveFallbackUrl =
    settings.fallback_base_url.trim() || settings.base_url.trim()
  const savedFallbackUrl =
    snapshot.settings.summary.fallback_base_url?.trim() ||
    snapshot.settings.summary.base_url
  const savedFallbackOrigin = urlOrigin(savedFallbackUrl)
  const draftFallbackOrigin = urlOrigin(effectiveFallbackUrl)
  const fallbackOriginChanged = Boolean(
    settings.fallback_enabled &&
    !settings.fallback_reuse_key &&
    savedFallbackOrigin &&
    draftFallbackOrigin &&
    savedFallbackOrigin !== draftFallbackOrigin
  )
  const fallbackOriginMismatch = Boolean(
    settings.fallback_enabled &&
    !settings.fallback_reuse_key &&
    !fallbackExternalKey &&
    snapshot.settings.summary.fallback_credential_origin &&
    savedFallbackOrigin &&
    snapshot.settings.summary.fallback_credential_origin !== savedFallbackOrigin
  )
  const savedFallbackReady =
    Boolean(snapshot.settings.summary.fallback_enabled) &&
    Boolean(snapshot.settings.summary.fallback_model?.trim()) &&
    (snapshot.settings.summary.fallback_reuse_key !== false
      ? Boolean(snapshot.secret_status.summary) && !summaryOriginMismatch
      : Boolean(snapshot.secret_status.summary_fallback) &&
        !fallbackOriginMismatch)

  return (
    <section
      id="summary-settings-target"
      className="connection-settings-target"
      tabIndex={-1}
      aria-label={t("AI摘要设置")}
    >
      <h2 className="section-heading">{t("AI 摘要")}</h2>
      <p className="section-description">{t("连接兼容 OpenAI 的服务。")}</p>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          setFormError("")
          if (
            !summaryExternalKey &&
            (summaryOriginChanged || summaryOriginMismatch) &&
            !secret.trim()
          ) {
            setFormError(
              t("更换服务地址后，请填写新地址对应的 API Key 再保存。")
            )
            return
          }
          if (
            settings.fallback_enabled &&
            !settings.fallback_reuse_key &&
            !fallbackExternalKey &&
            (fallbackOriginChanged || fallbackOriginMismatch) &&
            !fallbackSecret.trim()
          ) {
            setFormError(
              t(
                "更换回退服务地址后，请填写新地址对应的回退模型 API Key 再保存。"
              )
            )
            return
          }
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
                const result = await api.secret(
                  "summary",
                  secret,
                  expected,
                  settings.base_url.trim()
                )
                if (result && secretRevision.current === expected) {
                  secretRevision.current = result.revision
                }
                if (result?.settings_revision !== undefined) {
                  setDraftRevision(result.settings_revision)
                }
              }
              if (!settings.fallback_reuse_key && fallbackSecret.trim()) {
                const expected = fallbackSecretRevision.current
                const result = await api.secret(
                  "summary_fallback",
                  fallbackSecret,
                  expected,
                  effectiveFallbackUrl
                )
                if (result && fallbackSecretRevision.current === expected) {
                  fallbackSecretRevision.current = result.revision
                }
                if (result?.settings_revision !== undefined) {
                  setDraftRevision(result.settings_revision)
                }
              }
            },
            t("摘要设置已保存")
          ).then((ok) => {
            if (ok) {
              setSecret("")
              setFallbackSecret("")
            }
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
          <ChoiceField
            label={t("摘要风格")}
            value={settings.style}
            onChange={(value) =>
              setSettings({ ...settings, style: value as SummaryStyle })
            }
            options={[
              { value: "concise", label: t("精简（1 句核心要点）") },
              { value: "standard", label: t("标准（1–3 句自然播报）") },
              { value: "detailed", label: t("详细（保留背景与具体细节）") },
            ]}
            description={t("控制播报摘要的详略程度，原文始终完整保留。")}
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
          <div className="settings-group-card mt-2">
            <Preference
              label={t("启用故障回退模型")}
              description={t(
                "主模型超时、限流或不可用时自动切换至备用模型重试一次。"
              )}
              checked={settings.fallback_enabled}
              onChange={(checked) =>
                setSettings({ ...settings, fallback_enabled: checked })
              }
            />
            {settings.fallback_enabled && (
              <FieldGroup>
                <TextField
                  label={t("回退模型")}
                  value={settings.fallback_model}
                  onChange={(event) =>
                    setSettings({
                      ...settings,
                      fallback_model: event.target.value,
                    })
                  }
                  placeholder={t("例如：gpt-4o-mini 或 qwen-turbo")}
                  required
                  spellCheck={false}
                />
                <TextField
                  label={t("回退服务地址（选填）")}
                  value={settings.fallback_base_url}
                  onChange={(event) =>
                    setSettings({
                      ...settings,
                      fallback_base_url: event.target.value,
                    })
                  }
                  type="url"
                  placeholder={t("留空则复用主 AI 摘要服务地址")}
                  spellCheck={false}
                />
                <Preference
                  label={t("复用主 AI 摘要 API Key")}
                  description={t(
                    "若备用模型与主模型在同一个中转站或账号下，可直接复用现有密钥。"
                  )}
                  checked={settings.fallback_reuse_key}
                  onChange={(checked) =>
                    setSettings({ ...settings, fallback_reuse_key: checked })
                  }
                />
                {!settings.fallback_reuse_key && (
                  <SecretField
                    name="summary_fallback"
                    label={t("回退模型 API Key")}
                    value={fallbackSecret}
                    onChange={(value) => {
                      if (!fallbackSecret)
                        fallbackSecretRevision.current = Math.max(
                          fallbackSecretRevision.current,
                          snapshot.secret_revisions?.summary_fallback ?? 0
                        )
                      setFallbackSecret(value)
                    }}
                  />
                )}
              </FieldGroup>
            )}
          </div>
        </FieldGroup>
        {formError && (
          <p className="form-hint mt-2 text-destructive" role="alert">
            {formError}
          </p>
        )}
        {(summaryOriginMismatch || fallbackOriginMismatch) && (
          <p className="form-hint mt-2 text-destructive" role="alert">
            {t(
              "服务地址已变更，旧 API Key 已停止发送到新地址，请填写并保存新地址对应的 API Key。"
            )}
          </p>
        )}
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
          {settings.fallback_enabled && (
            <BusyButton
              type="button"
              variant="outline"
              busy={pending.has("test-summary-fallback")}
              tooltip={t("测试已保存的回退模型配置")}
              disabled={!savedFallbackReady}
              onClick={() => {
                void perform(
                  "test-summary-fallback",
                  () => api.test("summary_fallback"),
                  t("回退模型测试成功")
                )
              }}
            >
              {t("测试回退模型")}
            </BusyButton>
          )}
        </div>
      </form>
      <Alert className="mt-5">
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
