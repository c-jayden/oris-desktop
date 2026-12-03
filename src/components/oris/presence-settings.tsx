import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Configure the speaking mode and shared idle threshold, with optional camera assistance.
import { CameraPanel } from "@/components/oris/camera-panel"
import {
  BusyButton,
  ChoiceField,
  NumberField,
  Preference,
} from "@/components/oris/form-controls"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Separator } from "@/components/ui/separator"
import { api, type PresenceAction } from "@/lib/api"
import { usePermissions } from "@/lib/permissions"
import { presenceLabels } from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import { Camera, Fingerprint } from "lucide-react"
import { useRef, useState } from "react"

export function PresenceSettings({
  guided = false,
}: { guided?: boolean } = {}) {
  useLanguage()

  const { snapshot, perform, pending, confirm, saveSettings } = useWorkspace()
  const { report } = usePermissions()
  const [idle, setIdle] = useState(snapshot.settings.idle_seconds)
  const idleWrites = useRef(Promise.resolve())
  const presence = snapshot.presence
  const cameraAvailable = snapshot.capabilities?.camera_assist !== false
  const cameraEnabled = snapshot.settings.camera_assist_enabled
  const cameraPermission = report?.camera ?? presence.camera_permission
  const cameraCanUse =
    cameraPermission === "authorized" ||
    (snapshot.capabilities?.platform === "windows" &&
      !["denied", "restricted", "unavailable"].includes(cameraPermission))
  const mode = !snapshot.settings.presence_enabled
    ? "manual"
    : cameraEnabled
      ? "camera"
      : "activity"
  const action = (name: PresenceAction, message: string) => {
    void perform(
      `presence:${name}`,
      async () => {
        if (name === "enroll" || name === "verify" || name === "enroll_add") {
          const result = await api.verifyIdentity(name)
          if (
            result.outcome !== "enrolled" &&
            result.outcome !== "owner" &&
            result.outcome !== "updated"
          )
            throw new Error(result.detail)
          return result
        }
        return api.presence(name)
      },
      (result) =>
        name === "verify" &&
        (result as { applied?: boolean })?.applied === false
          ? t("身份匹配；在场状态已变化，请重新核验。")
          : message
    )
  }
  return (
    <>
      {!guided && <h2 className="section-heading">{t("在场感知")}</h2>}
      <p className="section-description">
        {t("自动模式下，离开时暂缓播报，回来后补播。")}
      </p>
      <ChoiceField
        label={t("播报模式")}
        value={mode}
        disabled={pending.has("settings")}
        onChange={(value) =>
          void saveSettings({
            presence_enabled: value !== "manual",
            camera_assist_enabled: value === "camera",
          })
        }
        options={[
          { value: "activity", label: t("键鼠活动 · 自动播报") },
          ...(cameraAvailable || cameraEnabled
            ? [{ value: "camera", label: t("摄像头辅助 · 自动播报") }]
            : []),
          { value: "manual", label: t("手动播报") },
        ]}
        description={
          guided
            ? undefined
            : t("根据键鼠活动判断在场；摄像头辅助会在空闲到期时再次确认。")
        }
      />
      {!guided && (
        <div className="mt-4">
          <NumberField
            label={t("空闲多久后视为离开（秒）")}
            value={idle}
            onValueChange={(value) => {
              setIdle(value)
              if (
                Number.isInteger(value) &&
                value >= 15 &&
                value <= 3600 &&
                value !== idle
              )
                idleWrites.current = idleWrites.current.then(async () => {
                  await perform("idle-settings", () =>
                    api.settings({ idle_seconds: value })
                  )
                })
            }}
            min={15}
            max={3600}
            required
            description={t("摄像头辅助可确认你仍在场。锁屏后立即停止播报。")}
          />
          <div className="mt-4">
            <Preference
              label={t("每日首次在场开场简报")}
              description={t(
                "每天首次回到电脑前时，用一句简短语音概括今日日程与待处理消息（每天最多一次）。"
              )}
              checked={snapshot.settings.morning_briefing_enabled ?? false}
              disabled={pending.has("settings")}
              onChange={(value) =>
                void saveSettings({ morning_briefing_enabled: value })
              }
            />
          </div>
        </div>
      )}
      {snapshot.capabilities?.input_activity === false && (
        <Alert className="mt-4">
          <AlertDescription>
            {t("此平台暂不能读取键鼠活动，可使用手动播报。")}
          </AlertDescription>
        </Alert>
      )}
      {!cameraAvailable && (
        <Alert className="mt-4">
          <AlertDescription>
            {t("当前平台尚不支持摄像头辅助，可继续使用键鼠活动或手动播报。")}
          </AlertDescription>
        </Alert>
      )}
      {cameraAvailable &&
        (cameraEnabled ||
          (!guided &&
            (presence.enrolled || presence.identity_storage_error))) && (
          <>
            {!guided && <Separator className="form-separator" />}
            <h3 className="section-heading">
              {guided ? t("摄像头辅助") : t("摄像头辅助与本人身份")}
            </h3>
            <CameraPanel
              compact={guided}
              deviceId={snapshot.settings.camera_device_id || "default"}
              authorized={cameraCanUse}
              busy={
                pending.has("presence:enroll") ||
                pending.has("presence:verify") ||
                pending.has("presence:enroll_add")
              }
              onDeviceChange={(id) => saveSettings({ camera_device_id: id })}
            />
            <div className={guided ? "setup-identity-row" : "contents"}>
              <div className="mb-4 flex flex-wrap items-center gap-2">
                {!guided && (
                  <Badge variant="secondary">
                    {presenceLabels[presence.state] || presence.state}
                  </Badge>
                )}
                <Badge variant="outline">
                  {presence.identity_storage_error
                    ? t("身份档案暂不可读")
                    : presence.enrolled
                      ? t("已录入本人身份 · {0} 组角度", [
                          presence.identity_samples ?? 1,
                        ])
                      : t("尚未录入身份")}
                </Badge>
                {guided && !presence.identity_storage_error && (
                  <span className="form-hint">{t("人脸特征仅保存在本机")}</span>
                )}
              </div>
              {(!guided || presence.identity_storage_error) && (
                <Alert>
                  <Fingerprint />
                  <AlertTitle>
                    {presence.identity_storage_error
                      ? t("需要恢复身份档案访问")
                      : systemText(presence.reason) || t("等待身份核验")}
                  </AlertTitle>
                  <AlertDescription>
                    {presence.identity_valid && presence.state === "present"
                      ? t("已确认你仍在电脑前。")
                      : t("在本机识别，不保存照片；人脸特征仅保存在本机。")}
                  </AlertDescription>
                </Alert>
              )}
              <div className="form-footer">
                {!cameraCanUse && (
                  <BusyButton
                    variant="outline"
                    busy={pending.has("presence:request_camera")}
                    onClick={() =>
                      action(
                        cameraPermission === "denied" ||
                          cameraPermission === "restricted"
                          ? "open_camera_settings"
                          : "request_camera",
                        cameraPermission === "denied" ||
                          cameraPermission === "restricted"
                          ? t("请在系统设置中允许摄像头访问。")
                          : t("请允许摄像头访问。")
                      )
                    }
                  >
                    <Camera data-icon="inline-start" />
                    {t("允许使用摄像头")}
                  </BusyButton>
                )}
                {presence.identity_storage_error && (
                  <BusyButton
                    variant="outline"
                    busy={pending.has("presence:unlock_identity")}
                    onClick={() =>
                      action("unlock_identity", t("档案访问已恢复"))
                    }
                  >
                    {t("恢复身份档案访问")}
                  </BusyButton>
                )}
                {!presence.enrolled && !presence.identity_storage_error && (
                  <BusyButton
                    disabled={!cameraCanUse || pending.has("presence:verify")}
                    busy={pending.has("presence:enroll")}
                    onClick={() => action("enroll", t("本人身份已成功录入"))}
                  >
                    <Camera data-icon="inline-start" />
                    {t("录入本人身份")}
                  </BusyButton>
                )}
                {(!guided || presence.enrolled) && (
                  <BusyButton
                    variant={presence.enrolled ? "default" : "outline"}
                    disabled={
                      !presence.enrolled ||
                      Boolean(presence.identity_storage_error) ||
                      !cameraCanUse ||
                      pending.has("presence:enroll") ||
                      pending.has("presence:enroll_add")
                    }
                    busy={pending.has("presence:verify")}
                    onClick={() => action("verify", t("本人身份核验通过"))}
                  >
                    {t("立即核验")}
                  </BusyButton>
                )}
                {!guided && presence.enrolled && (
                  <BusyButton
                    variant="outline"
                    disabled={
                      !cameraCanUse ||
                      (presence.identity_samples ?? 1) >= 5 ||
                      pending.has("presence:verify")
                    }
                    busy={pending.has("presence:enroll_add")}
                    onClick={() =>
                      action("enroll_add", t("当前角度样本已补充"))
                    }
                  >
                    {t("补充当前角度")}
                  </BusyButton>
                )}
                {!guided && presence.enrolled && (
                  <Button
                    variant="destructive"
                    onClick={() =>
                      confirm({
                        title: t("移除本人身份？"),
                        description: t(
                          "本机的人脸特征将被删除。之后可改用键鼠模式，或重新录入本人身份。"
                        ),
                        label: t("移除身份"),
                        destructive: true,
                        onConfirm: () => api.presence("forget").then(() => {}),
                      })
                    }
                  >
                    {t("移除身份")}
                  </Button>
                )}
              </div>
            </div>
            {!guided && presence.enrolled && (
              <p className="form-hint mt-3">
                {t("每次保持一个角度，最多 5 组。更换本人需先移除现有身份。")}
              </p>
            )}
            {(pending.has("presence:enroll") ||
              pending.has("presence:verify") ||
              pending.has("presence:enroll_add")) && (
              <p className="form-hint mt-3" role="status">
                {t("请保持不动，确保完整面部入镜。")}
              </p>
            )}
          </>
        )}
    </>
  )
}
