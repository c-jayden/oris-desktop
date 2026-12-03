// Mail IMAP connection & authentication fields (password or RFC 7628 XOAUTH2).
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { ChoiceField, NumberField, TextField } from "../form-controls"
import type { Source } from "@/lib/api"

export function MailConnectionFields({
  source,
  hasFileStore,
  authMode,
  onAuthModeChange,
  credentialMode,
  onCredentialModeChange,
  password,
  onPasswordChange,
  secretEnv,
  onSecretEnvChange,
  host,
  onHostChange,
  port,
  onPortChange,
}: {
  source: Source | null
  hasFileStore: boolean
  authMode: "password" | "xoauth2"
  onAuthModeChange: (value: "password" | "xoauth2") => void
  credentialMode: string
  onCredentialModeChange: (value: string) => void
  password: string
  onPasswordChange: (value: string) => void
  secretEnv: string
  onSecretEnvChange: (value: string) => void
  host: string
  onHostChange: (value: string) => void
  port: number
  onPortChange: (value: number) => void
}) {
  useLanguage()
  const isOAuth = authMode === "xoauth2"
  return (
    <>
      <ChoiceField
        label={t("认证方式")}
        value={authMode}
        onChange={(value) =>
          onAuthModeChange(value === "xoauth2" ? "xoauth2" : "password")
        }
        options={[
          { value: "password", label: t("密码 / 授权码（常规 IMAP）") },
          {
            value: "xoauth2",
            label: t("OAuth2 访问令牌（XOAUTH2）"),
          },
        ]}
        description={
          isOAuth
            ? t("适用于仅支持 OAuth2 的邮箱（如 Gmail、Outlook 企业版）。")
            : undefined
        }
      />
      <ChoiceField
        label={t("授权码保存方式")}
        value={credentialMode}
        onChange={onCredentialModeChange}
        options={[
          {
            value: "keychain",
            label: hasFileStore
              ? t("在应用内填写（推荐）")
              : t("系统钥匙串（推荐）"),
          },
          {
            value: "env",
            label: t("引用已有环境变量（高级）"),
          },
        ]}
      />
      {credentialMode === "keychain" ? (
        <TextField
          label={isOAuth ? t("OAuth2 访问令牌") : t("授权码或应用密码")}
          value={password}
          disabled={source?.config.credential_origin === "process_env"}
          onChange={(event) => onPasswordChange(event.target.value)}
          type="password"
          autoComplete="new-password"
          placeholder={
            source?.config.password_configured
              ? t("已配置，留空保留")
              : isOAuth
                ? t("粘贴有效的 OAuth2 Access Token")
                : t("填写邮箱专用授权码")
          }
          description={
            source?.config.credential_origin === "process_env"
              ? t("由外部配置管理，请修改配置后重启。")
              : hasFileStore
                ? t("测试通过后才更新连接；留空保留现有授权码。")
                : isOAuth
                  ? t("通过 IMAP AUTHENTICATE XOAUTH2 只读鉴权。")
                  : t("填写邮箱提供的专用授权码。")
          }
        />
      ) : (
        <TextField
          label={t(".env 授权码变量")}
          value={secretEnv}
          onChange={(event) => onSecretEnvChange(event.target.value)}
          required
          pattern="ORIS_[A-Za-z0-9_]+"
          spellCheck={false}
          description={t(
            "例如 ORIS_WORK_MAIL_PASSWORD；可在本页切换保存方式。"
          )}
        />
      )}
      <TextField
        label={t("IMAP 服务器")}
        placeholder="imap.example.com"
        value={host}
        onChange={(event) => onHostChange(event.target.value)}
        required
        spellCheck={false}
        description={t(
          "填写邮箱服务商提供的 IMAP 地址，默认使用 TLS 端口 993。"
        )}
      />
      <NumberField
        label={t("TLS 端口")}
        value={port}
        onValueChange={onPortChange}
        min={1}
        max={65535}
        required
      />
    </>
  )
}
