// Coordinate voice selection, provider credentials, output devices and revisioned settings writes.
import { AppLanguageSettings } from "./app-language-settings"
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useEffect, useRef, useState } from "react"
import {
  api,
  MINIMAX_CONSOLE_URL,
  type OutputDevice,
  type SettingsPatch,
} from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText, sampleGreeting } from "@/lib/presentation"
import { VoicePicker } from "./voice-picker"
import { VoiceParameters } from "./voice-parameters"
import { SampleStatus } from "./sample-status"
import { BusyButton, ChoiceField, Preference, TextField } from "./form-controls"
import { Button } from "@/components/ui/button"
import {
  Sheet,
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
  SheetFooter,
} from "@/components/ui/sheet"
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
import { ExternalLink, SlidersHorizontal } from "lucide-react"

type SaveKind = "voice" | "output" | "key" | "parameters"

export function VoiceSettings() {
  useLanguage()

  const { snapshot, perform, pending, saveSettings } = useWorkspace()
  const [voice, setVoice] = useState(snapshot.settings.speech.voice_id)
  const [output, setOutput] = useState(snapshot.settings.output_device)
  const [secret, setSecret] = useState("")
  const secretDraft = useRef("")
  const keyRevision = useRef(snapshot.secret_revisions?.minimax ?? 0)
  const submittedSecret = useRef<string | null>(null)
  const [voiceRevision, setVoiceRevision] = useState(0)
  const [devices, setDevices] = useState<OutputDevice[]>([])
  const [deviceError, setDeviceError] = useState("")
  const [saving, setSaving] = useState(0)
  const savingCount = useRef(0)
  const [errors, setErrors] = useState<Partial<Record<SaveKind, string>>>({})
  const errorsRef = useRef<Partial<Record<SaveKind, string>>>({})
  const queue = useRef<Promise<unknown>>(Promise.resolve())
  const versions = useRef<Record<SaveKind, number>>({
    voice: 0,
    output: 0,
    key: 0,
    parameters: 0,
  })
  const alive = useRef(true)
  const [open, setOpen] = useState(false)
  const [panel, setPanel] = useState<"parameters" | "audition">("parameters")
  const sheetOrigin = useRef<HTMLButtonElement | null>(null)
  const openRef = useRef(false)
  const [editorMounted, setEditorMounted] = useState(false)
  const [editorSession, setEditorSession] = useState(0)
  const [sampleDraft, setSample] = useState<string | null>(null)
  const sample =
    sampleDraft ??
    (snapshot.settings.output_language === "en"
      ? "Hello. This is ORIS. Your voice preview is ready."
      : sampleGreeting(snapshot.settings.salutation ?? "先生"))
  const origin = snapshot.secret_origins?.minimax
  const externalKey = origin === "env" || origin === "process_env"
  const updateErrors = (next: Partial<Record<SaveKind, string>>) => {
    errorsRef.current = next
    if (alive.current) setErrors(next)
  }
  useEffect(() => {
    alive.current = true
    let active = true
    void api
      .outputDevices()
      .then((result) => {
        if (active) setDevices(result)
      })
      .catch((reason) => {
        if (active) setDeviceError(errorText(reason))
      })
    return () => {
      active = false
      alive.current = false
    }
  }, [])
  // Serialize field patches, including drawer commits. A late result cannot overwrite a newer intent.
  const enqueue = (
    kind: SaveKind,
    task: () => Promise<unknown>,
    onSuccess?: () => void
  ): Promise<boolean> => {
    const version = ++versions.current[kind]
    savingCount.current += 1
    setSaving(savingCount.current)
    const execute = async () => {
      let failure = t("保存未完成，请重试。")
      let ok = false
      try {
        ok = await perform("voice-write", async () => {
          try {
            return await task()
          } catch (reason) {
            failure = errorText(reason)
            throw reason
          }
        })
      } catch (reason) {
        failure = errorText(reason)
      }
      if (alive.current && version === versions.current[kind]) {
        const next = { ...errorsRef.current }
        if (ok) delete next[kind]
        else next[kind] = failure
        updateErrors(next)
        if (ok) onSuccess?.()
      }
      savingCount.current -= 1
      if (alive.current) setSaving(savingCount.current)
      return ok
    }
    const result = queue.current.then(execute, execute)
    queue.current = result
    return result
  }
  const saveKey = () => {
    const value = secretDraft.current
    if (!value.trim() || submittedSecret.current === value || externalKey)
      return
    submittedSecret.current = value
    void enqueue(
      "key",
      async () => {
        const expected = keyRevision.current
        const result = await api.secret("minimax", value, expected)
        if (result && keyRevision.current === expected)
          keyRevision.current = result.revision
      },
      () => {
        if (secretDraft.current === value) {
          secretDraft.current = ""
          setSecret("")
        }
        setVoiceRevision((n) => n + 1)
      }
    ).finally(() => {
      if (submittedSecret.current === value) submittedSecret.current = null
    })
  }
  const changeOpen = (value: boolean) => {
    if (savingCount.current) return
    openRef.current = value
    if (value) {
      setEditorMounted(true)
      setEditorSession((n) => n + 1)
    } else {
      const next = { ...errorsRef.current }
      delete next.parameters
      updateErrors(next)
    }
    setOpen(value)
  }
  const blocked =
    saving > 0 ||
    pending.has("app-language") ||
    !!secret.trim() ||
    Object.keys(errors).length > 0 ||
    (open && panel === "parameters")
  const outputOptions = [
    { value: "default", label: t("跟随系统默认设备") },
    ...devices
      .filter((d) => d.id !== "default")
      .map((d) => ({ value: d.id, label: d.name })),
  ]
  if (!outputOptions.some((option) => option.value === output))
    outputOptions.push({ value: output, label: t("已选设备（暂未检测到）") })
  const saveParameters = (patch: SettingsPatch, revision?: number) =>
    enqueue(
      "parameters",
      () =>
        revision === undefined
          ? api.settings(patch)
          : api.settings(patch, revision),
      () => setVoiceRevision((n) => n + 1)
    )
  const sampleJob = snapshot.jobs.find(
    (job) => job.id === snapshot.onboarding?.sample_job_id
  )
  const sampleActive =
    sampleJob &&
    ![
      "completed",
      "failed",
      "cancelled",
      "skipped",
      "expired",
      "interrupted",
    ].includes(sampleJob.status)
  const closed = (event: Event) => {
    event.preventDefault()
    if (openRef.current) return
    setEditorMounted(false)
    sheetOrigin.current?.focus()
  }
  return (
    <Sheet open={open} onOpenChange={changeOpen}>
      <section className="voice-settings">
        <div className="voice-settings-heading">
          <div className="voice-settings-intro">
            <h2 className="section-heading">{t("让 ORIS 用熟悉的声音说话")}</h2>
            <p className="form-hint">{t("语音合成由 MiniMax 提供。")}</p>
          </div>
          <Button
            size="sm"
            variant="outline"
            aria-haspopup="dialog"
            aria-expanded={open && panel === "parameters"}
            disabled={saving > 0 || pending.has("test-minimax")}
            onClick={(event) => {
              sheetOrigin.current = event.currentTarget
              setPanel("parameters")
              changeOpen(true)
            }}
          >
            <SlidersHorizontal data-icon="inline-start" />
            {t("声音参数")}
          </Button>
        </div>
        {editorMounted && panel === "parameters" && (
          <VoiceParameters
            key={editorSession}
            speech={snapshot.settings.speech}
            revision={snapshot.settings_revision}
            saving={saving > 0}
            save={saveParameters}
            close={() => changeOpen(false)}
            closed={closed}
          />
        )}
        <FieldGroup>
          <AppLanguageSettings />
          <ChoiceField
            label={t("输出设备")}
            disabled={pending.has("test-minimax")}
            value={output}
            options={outputOptions}
            onChange={(value) => {
              setOutput(value)
              void enqueue("output", () =>
                api.settings({ output_device: value })
              )
            }}
          />
          {snapshot.capabilities?.platform === "macos" && (
            <Preference
              label={t("播报时降低其他媒体音量")}
              description={t(
                "播报期间调低系统默认输出设备上的音乐和视频音量，暂停或结束后恢复。"
              )}
              checked={snapshot.settings.duck_other_audio ?? false}
              disabled={pending.has("settings")}
              onChange={(value) =>
                void saveSettings({ duck_other_audio: value })
              }
            />
          )}
          {deviceError && (
            <p className="form-hint text-destructive" role="alert">
              {t("设备列表未能读取：")}
              {systemText(deviceError)}
            </p>
          )}
          <VoicePicker
            language={snapshot.settings.output_language ?? "zh"}
            key={`${snapshot.settings.output_language}:${snapshot.settings.speech.base_url}:${origin}:${snapshot.secret_status.minimax}:${voiceRevision}`}
            value={voice}
            onChange={(value) => {
              setVoice(value)
              void enqueue("voice", () =>
                api.settings({ speech: { voice_id: value } })
              )
            }}
            configured={snapshot.secret_status.minimax}
            addressChanged={false}
            disabled={
              saving > 0 ||
              pending.has("app-language") ||
              pending.has("test-minimax") ||
              !!secret.trim() ||
              !!errors.key
            }
          />
          <TextField
            label="API Key"
            action={
              <Button asChild variant="ghost" size="sm">
                <a
                  href={MINIMAX_CONSOLE_URL}
                  target="_blank"
                  rel="noopener noreferrer"
                  aria-label={t("MiniMax 控制台（在默认浏览器中打开）")}
                  aria-disabled={pending.has("minimax-console")}
                  onClick={(event) => {
                    event.preventDefault()
                    if (!pending.has("minimax-console"))
                      void perform("minimax-console", api.openMinimaxConsole)
                  }}
                >
                  {t("MiniMax 控制台")}
                  <ExternalLink data-icon="inline-end" />
                </a>
              </Button>
            }
            value={secret}
            type="password"
            autoComplete="new-password"
            disabled={externalKey || pending.has("test-minimax")}
            placeholder={
              origin === "unavailable" || origin === "legacy_pending"
                ? t("已保存的密钥暂不可读")
                : snapshot.secret_status.minimax
                  ? t("已配置，留空不修改")
                  : t("粘贴 API Key")
            }
            description={
              externalKey
                ? t("由外部配置管理，请修改配置后重启。")
                : t("输入后离开此框即可保存。")
            }
            onChange={(event) => {
              if (!secretDraft.current)
                keyRevision.current = Math.max(
                  keyRevision.current,
                  snapshot.secret_revisions?.minimax ?? 0
                )
              secretDraft.current = event.target.value
              setSecret(event.target.value)
            }}
            onBlur={saveKey}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault()
                saveKey()
              }
            }}
          />
          {(origin === "unavailable" || origin === "legacy_pending") && (
            <BusyButton
              variant="outline"
              size="sm"
              busy={pending.has("secret:minimax")}
              onClick={() => {
                void perform("secret:minimax", () =>
                  api.authorizeSecret("minimax")
                ).then((ok) => {
                  if (ok) setVoiceRevision((n) => n + 1)
                })
              }}
            >
              {snapshot.configuration
                ? t("迁移旧密钥")
                : t("恢复系统凭据库访问")}
            </BusyButton>
          )}
        </FieldGroup>
        <div aria-live="polite" className="voice-save-status">
          {saving > 0 && (
            <p className="form-hint" role="status">
              {t("正在保存声音设置…")}
            </p>
          )}
          {Object.entries(errors)
            .filter(([kind]) => kind !== "parameters")
            .map(([kind, message]) => (
              <div className="voice-save-error" key={kind}>
                <p className="form-hint text-destructive" role="alert">
                  {kind === "key"
                    ? t("密钥")
                    : kind === "voice"
                      ? t("音色")
                      : t("输出设备")}
                  {t("未保存：")}
                  {systemText(message)}
                </p>
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={saving > 0}
                  onClick={() => {
                    if (kind === "key") saveKey()
                    else if (kind === "voice")
                      void enqueue("voice", () =>
                        api.settings({ speech: { voice_id: voice } })
                      )
                    else
                      void enqueue("output", () =>
                        api.settings({ output_device: output })
                      )
                  }}
                >
                  {t("重试")}
                </Button>
              </div>
            ))}
          {Object.keys(errors).some((kind) => kind !== "parameters") && (
            <Button
              size="sm"
              variant="ghost"
              disabled={saving > 0}
              onClick={() => {
                setVoice(snapshot.settings.speech.voice_id)
                setOutput(snapshot.settings.output_device)
                secretDraft.current = ""
                keyRevision.current = Math.max(
                  keyRevision.current,
                  snapshot.secret_revisions?.minimax ?? 0
                )
                setSecret("")
                updateErrors({})
                setVoiceRevision((n) => n + 1)
              }}
            >
              {t("放弃未保存的更改")}
            </Button>
          )}
        </div>
        <div className="form-footer">
          <BusyButton
            variant="outline"
            busy={pending.has("test-minimax")}
            disabled={blocked || open || !snapshot.secret_status.minimax}
            onClick={() => {
              if (
                savingCount.current ||
                secretDraft.current.trim() ||
                Object.keys(errorsRef.current).length
              )
                return
              void perform(
                "test-minimax",
                () => api.test("minimax"),
                t("声音配置测试通过")
              )
            }}
          >
            {t("测试声音配置")}
          </BusyButton>
          {blocked && !open && (
            <p className="form-hint">{t("请先完成保存，再测试。")}</p>
          )}
        </div>
        <p className="form-hint mt-2">
          {t("配置测试会调用语音服务，可能产生费用；不会播放声音。")}
        </p>
        <div className="voice-audition">
          <Button
            variant="ghost"
            aria-haspopup="dialog"
            aria-expanded={open && panel === "audition"}
            disabled={saving > 0 || pending.has("test-minimax")}
            onClick={(event) => {
              sheetOrigin.current = event.currentTarget
              setPanel("audition")
              changeOpen(true)
            }}
          >
            {t("试听一句话")}
          </Button>
        </div>
        {editorMounted && panel === "audition" && (
          <SheetContent
            className="info-sheet voice-audition-sheet"
            onCloseAutoFocus={closed}
          >
            <SheetHeader>
              <SheetTitle>{t("试听一句话")}</SheetTitle>
              <SheetDescription>
                {t("使用已保存的设置试听，仍遵守在场和勿扰规则。")}
              </SheetDescription>
            </SheetHeader>
            <div className="info-sheet-body">
              <Field>
                <FieldLabel htmlFor="voice-sample">{t("试听文本")}</FieldLabel>
                <Textarea
                  id="voice-sample"
                  value={sample}
                  onChange={(event) => setSample(event.target.value)}
                  rows={5}
                  maxLength={2000}
                />
              </Field>
              {blocked && (
                <p className="form-hint">{t("请先完成保存，再试听。")}</p>
              )}
              <SampleStatus />
            </div>
            <SheetFooter className="voice-audition-actions">
              <Button variant="outline" onClick={() => changeOpen(false)}>
                {t("关闭试听")}
              </Button>
              <BusyButton
                variant="outline"
                disabled={
                  blocked ||
                  !sample.trim() ||
                  !snapshot.secret_status.minimax ||
                  Boolean(sampleActive)
                }
                busy={pending.has("sample")}
                onClick={() => {
                  if (
                    savingCount.current ||
                    secretDraft.current.trim() ||
                    Object.keys(errorsRef.current).length
                  )
                    return
                  void perform(
                    "sample",
                    () => api.sample(sample.trim()),
                    t("试听已加入队列")
                  )
                }}
              >
                {sampleActive ? t("试听已在队列中") : t("加入试听队列")}
              </BusyButton>
            </SheetFooter>
          </SheetContent>
        )}
      </section>
    </Sheet>
  )
}
