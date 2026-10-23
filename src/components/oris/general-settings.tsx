import { AppLanguageSettings } from "@/components/oris/app-language-settings"
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Settings forms send small changes to Rust. Secret values are handled separately.
import {
  BusyButton,
  ChoiceField,
  NumberField,
  Preference,
  TextField,
} from "@/components/oris/form-controls"
import { ShortcutSettings } from "@/components/oris/shortcut-settings"
import { useTheme } from "@/components/theme-provider"
import { Button } from "@/components/ui/button"
import { FieldGroup } from "@/components/ui/field"
import { Separator } from "@/components/ui/separator"
import { useWorkspace } from "@/lib/workspace"
import { useState } from "react"

export function GeneralSettings() {
  useLanguage()

  const { snapshot, pending, saveSettings } = useWorkspace()
  const { theme, setTheme } = useTheme()
  const [salutation, setSalutation] = useState(
    snapshot.settings.salutation ?? "先生"
  )
  const [host, setHost] = useState(snapshot.settings.server.host)
  const [port, setPort] = useState(snapshot.settings.server.port)
  return (
    <>
      <h2 className="section-heading">{t("通用设置")}</h2>
      <AppLanguageSettings />
      <p className="section-description">
        {t("关闭窗口后，ORIS 仍会接收和播报消息。")}
      </p>
      <form
        className="mb-4"
        onSubmit={(event) => {
          event.preventDefault()
          void saveSettings({ salutation: salutation.trim() }, t("称呼已保存"))
        }}
      >
        <TextField
          label={t("称呼")}
          value={salutation}
          onChange={(event) => setSalutation(event.target.value)}
          maxLength={40}
          placeholder={t("例如：先生")}
          description={t("用于问候语，留空不添加称呼。")}
          action={
            <BusyButton type="submit" busy={pending.has("settings")}>
              {t("保存称呼")}
            </BusyButton>
          }
        />
      </form>
      <FieldGroup>
        <ChoiceField
          label={t("外观")}
          value={theme}
          onChange={(value) => {
            const next = value as "light" | "dark" | "system"
            if (!snapshot.configuration) setTheme(next)
            else void saveSettings({ theme: next })
          }}
          options={[
            { value: "system", label: t("跟随系统") },
            { value: "light", label: t("浅色") },
            { value: "dark", label: t("深色") },
          ]}
        />
      </FieldGroup>
      <div className="mt-4">
        <Preference
          label={t("登录时启动")}
          checked={snapshot.settings.autostart}
          onChange={(value) => {
            void saveSettings({ autostart: value })
          }}
          disabled={pending.has("settings")}
        />
      </div>
      <Separator className="form-separator" />
      <div
        id="connection-settings-target"
        className="connection-settings-target"
        tabIndex={-1}
        aria-label={t("连接设置")}
      >
        <h3 className="section-heading">{t("连接设置")}</h3>
        <Preference
          label={t("允许外部请求接入")}
          description={t("每个来源使用独立令牌，可在“接入”中管理。")}
          checked={snapshot.settings.server.enabled}
          onChange={(value) => {
            void saveSettings({ server: { enabled: value } })
          }}
          disabled={pending.has("settings")}
        />
        <form
          className="mt-4"
          onSubmit={(event) => {
            event.preventDefault()
            void saveSettings({ server: { host, port } }, t("连接设置已保存"))
          }}
        >
          <FieldGroup>
            <ChoiceField
              label={t("监听范围")}
              value={host}
              onChange={setHost}
              options={[
                { value: "127.0.0.1", label: t("仅这台电脑（127.0.0.1）") },
                { value: "0.0.0.0", label: t("允许局域网（0.0.0.0）") },
              ]}
            />
            <NumberField
              label={t("端口")}
              value={port}
              onValueChange={(value) => setPort(value)}

              min={1024}
              max={65535}
              required
            />
          </FieldGroup>
          <div className="form-footer">
            <BusyButton type="submit" busy={pending.has("settings")}>
              {t("保存接口设置")}
            </BusyButton>
          </div>
        </form>
        <Separator className="form-separator" />
      </div>
      <ShortcutSettings />
      <Separator className="form-separator" />
      <Button
        variant="outline"
        onClick={() => {
          void saveSettings(
            { onboarding_completed: false },
            t("首次引导已恢复，回到待播消息继续")
          )
        }}
      >
        {t("重新显示首次引导")}
      </Button>
    </>
  )
}

// Show live permission checks and controls for stored app data.
