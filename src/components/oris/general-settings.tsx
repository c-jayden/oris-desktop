import { AppLanguageSettings } from "@/components/oris/app-language-settings"
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import {
  BusyButton,
  ChoiceField,
  Preference,
  TextField,
} from "@/components/oris/form-controls"
import { useTheme } from "@/components/theme-provider"
import { Button } from "@/components/ui/button"
import { FieldGroup } from "@/components/ui/field"
import { useWorkspace } from "@/lib/workspace"
import { useState } from "react"

export function GeneralSettings({ onOpenGuide }: { onOpenGuide?: () => void }) {
  useLanguage()

  const { snapshot, pending, saveSettings } = useWorkspace()
  const { theme, setTheme } = useTheme()
  const [salutation, setSalutation] = useState(
    snapshot.settings.salutation ?? "先生"
  )
  return (
    <section className="general-preferences">
      <div className="voice-settings-heading">
        <h2 className="section-heading">{t("通用设置")}</h2>
        <Button
          variant="outline"
          disabled={pending.has("settings")}
          onClick={onOpenGuide}
        >
          {t("打开配置引导")}
        </Button>
      </div>
      <AppLanguageSettings />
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
        {snapshot.capabilities?.platform === "macos" && (
          <Preference
            label={t("在 Dock 中显示")}
            description={t(
              "关闭后，打开主窗口时仍会在 Dock 显示，关闭窗口隐藏到菜单栏后自动从 Dock 隐藏。"
            )}
            checked={snapshot.settings.show_in_dock}
            onChange={(value) => void saveSettings({ show_in_dock: value })}
            disabled={pending.has("settings")}
          />
        )}
        <Preference
          label={t("登录时启动")}
          description={t("关闭窗口后，ORIS 仍会接收和播报消息。")}
          checked={snapshot.settings.autostart}
          onChange={(value) => {
            void saveSettings({ autostart: value })
          }}
          disabled={pending.has("settings")}
        />
      </div>
    </section>
  )
}
