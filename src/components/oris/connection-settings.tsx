import { useState } from "react"
import { t } from "@/lib/i18n"
import { useWorkspace } from "@/lib/workspace"
import {
  BusyButton,
  ChoiceField,
  NumberField,
  Preference,
} from "./form-controls"
import { FieldGroup } from "@/components/ui/field"
export function ConnectionSettings() {
  const { snapshot, pending, saveSettings } = useWorkspace()
  const [host, setHost] = useState(snapshot.settings.server.host)
  const [port, setPort] = useState(snapshot.settings.server.port)
  return (
    <div className="info-sheet-body space-y-5">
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
    </div>
  )
}
