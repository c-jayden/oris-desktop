import {
  keyPage,
  minimaxSite,
  siteEndpoints,
  type MiniMaxSite,
} from "@/lib/minimax-sites"
// Coordinate voice selection, provider credentials, output devices and revisioned settings writes.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useEffect, useRef, useState } from "react"
import {
  api,
  type CaptionMode,
  type OutputDevice,
  type SettingsPatch,
  type SpeechProvider,
} from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { errorText, sampleGreeting } from "@/lib/presentation"
import { VoicePicker } from "./voice-picker"
import { VoiceParameters } from "./voice-parameters"
import { OpenAiTtsSettings } from "./openai-tts-settings"
import { SampleStatus } from "./sample-status"
import { BusyButton, ChoiceField, Preference, TextField } from "./form-controls"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { Separator } from "@/components/ui/separator"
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

type VoiceSettingsProps = {
  guideStep?: string
  guided?: boolean
  onContinue?: () => void
}
export function VoiceSettings(props: VoiceSettingsProps = {}) {
  const { snapshot } = useWorkspace()
  return (
    <VoiceSettingsForm key={snapshot.settings.speech.base_url} {...props} />
  )
}
function VoiceSettingsForm({
  guideStep,
  guided = false,
  onContinue,
}: { guideStep?: string; guided?: boolean; onContinue?: () => void } = {}) {
  useLanguage()

  const { snapshot, perform, pending, saveSettings } = useWorkspace()
  const speech = snapshot.settings.speech
  const activeProvider: SpeechProvider =
    speech.provider === "openai" ? "openai" : "minimax"
  const captionMode: CaptionMode = snapshot.settings.caption_mode ?? "always"
  const activeSite = minimaxSite(speech.base_url)
  const original = speech.original_endpoint ?? speech.base_url
  const endpointOverride = snapshot.configuration?.overrides?.some(
    (item) => item.variable === "ORIS_MINIMAX_BASE_URL"
  )
  const originalSite = minimaxSite(original)
  const [draftSite, selectSite] = useState<MiniMaxSite | null>(null)
  const site = draftSite ?? activeSite
  const switching = site !== activeSite
  const targetOriginal = site === originalSite
  const endpoint =
    targetOriginal || site === "custom" ? original : siteEndpoints[site]
  const activeSlot =
    !speech.original_endpoint || speech.base_url === original
      ? "minimax"
      : speech.base_url === siteEndpoints.global
        ? "minimax_global"
        : speech.base_url === siteEndpoints.cn
          ? "minimax_cn"
          : "minimax_custom"
  const targetSlot = targetOriginal ? "minimax" : "minimax_" + site
  const candidate = snapshot.minimax_credentials?.[targetSlot]
  const [pasted, setPasted] = useState<{
    site: MiniMaxSite
    value: string
  } | null>(null)
  const [candidateKey, setCandidateKey] = useState("")
  const [candidateRevision, setCandidateRevision] = useState<number | null>(
    null
  )
  const continueLabel = snapshot.onboarding?.sample_completed
    ? t("下一步")
    : t("跳过试听")
  const consoleLink = keyPage(site)
  const candidateWrite = useRef<Promise<boolean> | null>(null)
  const saveCandidate = (value = candidateKey) => {
    if (candidateWrite.current) return candidateWrite.current
    if (!value.trim()) return Promise.resolve(true)
    const task = perform("minimax-site-key", async () => {
      await api.secret(
        targetSlot,
        value.trim(),
        candidateRevision ?? candidate?.revision ?? 0
      )
      setCandidateKey("")
      setCandidateRevision(null)
    }).finally(() => {
      candidateWrite.current = null
    })
    candidateWrite.current = task
    return task
  }
  const chooseSite = async (option: MiniMaxSite) => {
    if (switching && !(await saveCandidate())) return
    setCandidateKey("")
    setCandidateRevision(null)
    setPasted(null)
    selectSite(option)
    if (option === activeSite) return
    const restore = option === originalSite
    const slot = restore ? "minimax" : "minimax_" + option
    if (!snapshot.minimax_credentials?.[slot]?.verified) return
    const next =
      restore || option === "custom" ? original : siteEndpoints[option]
    await perform("minimax-site", () =>
      api.settings(
        { speech: { original_endpoint: original, base_url: next } },
        snapshot.settings_revision
      )
    )
  }
  const previewId = useRef<string | null>(null)
  const [previewing, setPreviewing] = useState(false)
  const stopPreview = () => {
    const id = previewId.current
    if (!id) return
    previewId.current = null
    void api.test("voice_preview_stop", id).catch(() => {})
  }
  useEffect(() => () => stopPreview(), [])
  const playPreview = async (activate = false) => {
    if (previewing || previewId.current) {
      stopPreview()
      return
    }
    if (activate && !(await saveCandidate())) return
    const id = crypto.randomUUID()
    previewId.current = id
    setPreviewing(true)
    try {
      await perform("voice-preview", async () => {
        if (sampleActive && sampleJob) await api.job(sampleJob.id, "skip")
        if (previewId.current !== id) return
        try {
          await api.test(
            "voice_preview_" +
              (activate ? (targetOriginal ? "original" : site) : "active"),
            id
          )
        } catch (error) {
          if (previewId.current !== id) return
          throw error
        }
        if (activate && previewId.current === id) {
          await api.settings(
            { speech: { original_endpoint: original, base_url: endpoint } },
            snapshot.settings_revision
          )
        }
      })
    } finally {
      previewId.current = null
      setPreviewing(false)
    }
  }
  const switchSite = async () => {
    if (
      pending.has("minimax-site") ||
      endpointOverride ||
      !(await saveCandidate())
    )
      return
    const revision = snapshot.settings_revision
    const ok = await perform("minimax-site", async () => {
      await api.test("minimax_" + (targetOriginal ? "original" : site))
      await api.settings(
        { speech: { original_endpoint: original, base_url: endpoint } },
        revision
      )
    })
    if (ok) {
      selectSite(null)
    }
  }
  const activeLanguage: "zh" | "en" = snapshot.settings.output_language ?? "zh"
  const [selectedProfileLang, setSelectedProfileLang] = useState<
    "zh" | "en" | null
  >(null)
  const editingLang = selectedProfileLang ?? activeLanguage
  const defaultProfileFor = (lang: "zh" | "en") =>
    lang === "en"
      ? { voice_id: "English_Trustworthy_Man", speed: 1.0, pitch: -2 }
      : { voice_id: "Chinese (Mandarin)_Gentleman", speed: 1.1, pitch: 0 }
  const savedProfileFor = (lang: "zh" | "en") =>
    lang === activeLanguage
      ? {
          voice_id: snapshot.settings.speech.voice_id,
          speed: snapshot.settings.speech.speed,
          pitch: snapshot.settings.speech.pitch,
        }
      : (snapshot.settings.speech.profiles?.[lang] ?? defaultProfileFor(lang))
  const [voiceDrafts, setVoiceDrafts] = useState<
    Partial<Record<"zh" | "en", string>>
  >({})
  const editingProfile = savedProfileFor(editingLang)
  const voice = voiceDrafts[editingLang] ?? editingProfile.voice_id
  const setVoice = (next: string) =>
    setVoiceDrafts((prev) => ({ ...prev, [editingLang]: next }))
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
  const [open, setOpen] = useState(guideStep === "sample")
  const [panel, setPanel] = useState<"parameters" | "audition">(
    guideStep === "sample" ? "audition" : "parameters"
  )
  const serviceHeading = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (guideStep === "voice") serviceHeading.current?.focus()
  }, [guideStep])
  const sheetOrigin = useRef<HTMLButtonElement | null>(null)
  const openRef = useRef(open)
  const [editorMounted, setEditorMounted] = useState(open)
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
  const [pasteHint, setPasteHint] = useState("")
  const editKey = (value: string, fromPaste = false) => {
    setPasted(fromPaste ? { site, value } : null)
    setPasteHint("")
    if (switching) {
      setCandidateRevision(candidateRevision ?? candidate?.revision ?? 0)
      setCandidateKey(value)
      return
    }
    if (!secretDraft.current)
      keyRevision.current = Math.max(
        keyRevision.current,
        snapshot.secret_revisions?.minimax ?? 0
      )
    secretDraft.current = value
    setSecret(value)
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
        const result = await api.secret(activeSlot, value, expected)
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
    ;(sheetOrigin.current ?? serviceHeading.current)?.focus()
  }
  return (
    <Sheet open={open} onOpenChange={changeOpen}>
      <section className="voice-settings" data-guided={guided || undefined}>
        {!guided && (
          <div className="voice-settings-heading">
            <div className="voice-settings-intro">
              <h2 className="section-heading">{t("声音与字幕")}</h2>
            </div>
          </div>
        )}
        {!guided && snapshot.tts_billing_blocked && (
          <Alert variant="destructive" className="mb-4">
            <AlertTitle>{t("语音服务额度不足")}</AlertTitle>
            <AlertDescription>
              {systemText(snapshot.tts_billing_blocked)}
              {t(" 充值、更换密钥或切换语音服务商后测试连接即可恢复语音播报。")}
            </AlertDescription>
          </Alert>
        )}
        {editorMounted && panel === "parameters" && (
          <VoiceParameters
            key={editorSession}
            speech={snapshot.settings.speech}
            activeLanguage={activeLanguage}
            initialLanguage={editingLang}
            revision={snapshot.settings_revision}
            saving={saving > 0}
            save={saveParameters}
            close={() => changeOpen(false)}
            closed={closed}
          />
        )}
        <FieldGroup>
          {!guided && (
            <>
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
              <Preference
                label={t("仅在接入耳机或外接音频时自动播报")}
                description={t(
                  "切回本机外放扬声器或指定耳机断开时自动暂缓并积累消息，连回后汇总播报。"
                )}
                checked={snapshot.settings.require_headphones ?? false}
                disabled={pending.has("settings")}
                onChange={(value) =>
                  void saveSettings({ require_headphones: value })
                }
              />
              <Separator className="form-separator" />
              <ChoiceField
                label={t("字幕显示模式")}
                value={captionMode}
                disabled={pending.has("settings")}
                onChange={(value) =>
                  void saveSettings({ caption_mode: value as CaptionMode })
                }
                options={[
                  {
                    value: "always",
                    label: t("始终开启（播报同步显示，欠费自动纯字幕）"),
                  },
                  {
                    value: "when_muted_or_unavailable",
                    label: t("静音、会议或语音不可用时显示纯字幕"),
                  },
                  {
                    value: "billing_fallback_only",
                    label: t("仅在语音欠费或额度不足时显示纯字幕"),
                  },
                  { value: "off", label: t("关闭") },
                ]}
                description={t(
                  "使用不抢占焦点的桌面悬浮字幕胶囊，锁屏、离开或定时勿扰期间不会弹出。"
                )}
              />
              <Separator className="form-separator" />
              {deviceError && (
                <p className="form-hint text-destructive" role="alert">
                  {t("设备列表未能读取：")}
                  {systemText(deviceError)}
                </p>
              )}
              <div
                className="minimax-sites"
                role="group"
                aria-label={t("语音服务商")}
              >
                <span>{t("语音服务商")}</span>
                {(
                  [
                    { id: "minimax", label: "MiniMax" },
                    { id: "openai", label: t("OpenAI 兼容") },
                  ] as const
                ).map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    aria-pressed={activeProvider === item.id}
                    disabled={saving > 0 || pending.has("settings")}
                    onClick={() => {
                      if (item.id !== activeProvider) {
                        void saveSettings({
                          speech: { provider: item.id },
                        })
                      }
                    }}
                  >
                    {item.label}
                  </button>
                ))}
              </div>
              {activeProvider === "minimax" && (
                <div className="voice-settings-heading voice-provider-heading">
                  <h3
                    className="section-heading"
                    ref={serviceHeading}
                    tabIndex={-1}
                  >
                    {t("MiniMax 语音服务")}
                  </h3>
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
              )}
            </>
          )}
          {!guided && activeProvider === "openai" ? (
            <OpenAiTtsSettings />
          ) : (
            <>
              <div
                className="minimax-sites"
                role="group"
                aria-label={t("账号站点")}
              >
                <span>{t("账号站点")}</span>
                {(
                  [
                    "cn",
                    "global",
                    ...(originalSite === "custom" || activeSite === "custom"
                      ? ["custom"]
                      : []),
                  ] as MiniMaxSite[]
                ).map((option) => (
                  <button
                    type="button"
                    key={option}
                    aria-pressed={option === site}
                    disabled={
                      endpointOverride ||
                      saving > 0 ||
                      Boolean(secret.trim()) ||
                      pending.has("test-minimax") ||
                      pending.has("minimax-site") ||
                      previewing
                    }
                    onClick={() => void chooseSite(option)}
                  >
                    {t(
                      option === "cn"
                        ? "国内站"
                        : option === "global"
                          ? "国际站"
                          : "自定义"
                    )}
                  </button>
                ))}
              </div>
              {endpointOverride && (
                <p className="form-hint">
                  {t("站点由 ORIS_MINIMAX_BASE_URL 指定。")}
                </p>
              )}
              {!switching && !guided && (
                <>
                  <div className="voice-lang-bar">
                    <div
                      className="minimax-sites"
                      role="group"
                      aria-label={t("播报语言档位")}
                    >
                      <span>{t("语言档位")}</span>
                      {(["zh", "en"] as const).map((lang) => (
                        <button
                          type="button"
                          key={lang}
                          aria-pressed={editingLang === lang}
                          disabled={saving > 0 || pending.has("test-minimax")}
                          onClick={() =>
                            setSelectedProfileLang(
                              lang === activeLanguage ? null : lang
                            )
                          }
                        >
                          {lang === "zh" ? t("中文") : "English"}
                        </button>
                      ))}
                    </div>
                  </div>
                  <VoicePicker
                    language={editingLang}
                    key={`${editingLang}:${snapshot.settings.speech.base_url}:${origin}:${snapshot.secret_status.minimax}:${voiceRevision}`}
                    value={voice}
                    onChange={(value) => {
                      setVoice(value)
                      void enqueue("voice", () =>
                        editingLang === activeLanguage
                          ? api.settings({ speech: { voice_id: value } })
                          : api.settings({
                              speech: {
                                profiles: {
                                  [editingLang]: {
                                    ...editingProfile,
                                    voice_id: value,
                                  },
                                },
                              },
                            })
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
                  <div className="voice-profile-meta">
                    <span>
                      {t("{0}参数：语速 {1} · 音调 {2}", [
                        editingLang === "zh" ? t("中文") : "English",
                        editingProfile.speed,
                        editingProfile.pitch,
                      ])}
                    </span>
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={saving > 0 || pending.has("test-minimax")}
                      onClick={(event) => {
                        sheetOrigin.current = event.currentTarget
                        setPanel("parameters")
                        changeOpen(true)
                      }}
                    >
                      {t("调整语速与音调")}
                    </Button>
                  </div>
                </>
              )}
              <TextField
                key={site}
                label="API Key"
                inputAction={
                  <Button
                    type="button"
                    variant="outline"
                    disabled={
                      (switching
                        ? candidate?.origin === "process_env"
                        : externalKey) ||
                      saving > 0 ||
                      pending.has("test-minimax") ||
                      pending.has("minimax-site")
                    }
                    onClick={async (event) => {
                      const input =
                        event.currentTarget.parentElement?.querySelector(
                          "input"
                        )
                      input?.focus()
                      try {
                        if (snapshot.capabilities?.platform === "macos") {
                          await api.pasteIntoKeyField()
                          return
                        }
                        const text = (
                          await navigator.clipboard.readText()
                        ).trim()
                        if (!input?.isConnected || input.disabled) return
                        if (!text || /[\r\n]/.test(text)) {
                          setPasteHint(t("请只复制一行 API Key。"))
                          return
                        }
                        editKey(text, true)
                        if (switching) void saveCandidate(text)
                        else saveKey()
                      } catch {
                        if (input?.isConnected)
                          setPasteHint(
                            snapshot.capabilities?.platform === "macos"
                              ? t("粘贴未完成，可按 ⌘V。")
                              : t("粘贴未完成，请使用粘贴快捷键。")
                          )
                      }
                    }}
                  >
                    {t("粘贴")}
                  </Button>
                }
                action={
                  <Button asChild variant="ghost" size="sm">
                    <a
                      href={consoleLink}
                      target="_blank"
                      rel="noopener noreferrer"
                      aria-label={t("MiniMax 控制台（在默认浏览器中打开）")}
                      aria-disabled={pending.has("minimax-console")}
                      onClick={(event) => {
                        event.preventDefault()
                        if (!pending.has("minimax-console"))
                          void perform("minimax-console", () =>
                            api.openExternalLink(consoleLink)
                          )
                      }}
                    >
                      {t("获取密钥")}
                      <ExternalLink data-icon="inline-end" />
                    </a>
                  </Button>
                }
                value={
                  (switching ? candidateKey : secret) ||
                  (pasted?.site === site ? pasted.value : "")
                }
                type="password"
                autoComplete="new-password"
                disabled={
                  (switching
                    ? candidate?.origin === "process_env"
                    : externalKey) ||
                  pending.has("test-minimax") ||
                  pending.has("minimax-site") ||
                  pending.has("minimax-site-key")
                }
                placeholder={
                  switching
                    ? candidate?.configured
                      ? t("已配置，留空不修改")
                      : t("粘贴 API Key")
                    : origin === "unavailable" || origin === "legacy_pending"
                      ? t("已保存的密钥暂不可读")
                      : snapshot.secret_status.minimax
                        ? t("已配置，留空不修改")
                        : t("粘贴 API Key")
                }
                description={
                  switching
                    ? undefined
                    : externalKey
                      ? t("由外部配置管理，请修改配置后重启。")
                      : guided
                        ? secret && !pasted
                          ? t("按回车保存")
                          : undefined
                        : t("输入后离开此框即可保存。")
                }
                onPaste={(event) => {
                  const text = event.clipboardData.getData("text/plain").trim()
                  event.preventDefault()
                  if (!text || /[\r\n]/.test(text)) {
                    setPasteHint(t("请只复制一行 API Key。"))
                    return
                  }
                  editKey(text, true)
                  if (switching) void saveCandidate(text)
                  else saveKey()
                }}
                onChange={(event) => editKey(event.target.value)}
                onBlur={() => (switching ? void saveCandidate() : saveKey())}
                onKeyDown={(event) => {
                  if (event.key === "Enter") {
                    event.preventDefault()
                    if (switching) void saveCandidate()
                    else saveKey()
                  }
                }}
              />
              {pasteHint && (
                <p role="status" className="form-hint">
                  {pasteHint}
                </p>
              )}
              {!switching &&
                (origin === "unavailable" || origin === "legacy_pending") && (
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
            </>
          )}
        </FieldGroup>
        {(guided || activeProvider === "minimax") && (
          <>
            {switching ? (
              <div className="form-footer">
                <BusyButton
                  busy={pending.has("minimax-site")}
                  disabled={
                    !previewing &&
                    !candidateKey.trim() &&
                    !candidate?.configured
                  }
                  onClick={() =>
                    guided ? void playPreview(true) : void switchSite()
                  }
                >
                  {guided
                    ? previewing
                      ? t("停止试听")
                      : t("播放试听")
                    : t("测试连接")}
                </BusyButton>
                {guided && onContinue && (
                  <Button
                    variant="ghost"
                    disabled={pending.size > 0}
                    onClick={async () => {
                      if (await saveCandidate()) onContinue()
                    }}
                  >
                    {continueLabel}
                  </Button>
                )}
              </div>
            ) : (
              <>
                <div aria-live="polite" className="voice-save-status">
                  {saving > 0 && !pasted && (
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
                                editingLang === activeLanguage
                                  ? api.settings({
                                      speech: { voice_id: voice },
                                    })
                                  : api.settings({
                                      speech: {
                                        profiles: {
                                          [editingLang]: {
                                            ...editingProfile,
                                            voice_id: voice,
                                          },
                                        },
                                      },
                                    })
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
                  {Object.keys(errors).some(
                    (kind) => kind !== "parameters"
                  ) && (
                    <Button
                      size="sm"
                      variant="ghost"
                      disabled={saving > 0}
                      onClick={() => {
                        setVoiceDrafts({})
                        setOutput(snapshot.settings.output_device)
                        secretDraft.current = ""
                        keyRevision.current = Math.max(
                          keyRevision.current,
                          snapshot.secret_revisions?.minimax ?? 0
                        )
                        setSecret("")
                        setPasted(null)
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
                    variant={guided ? "default" : "outline"}
                    busy={pending.has("test-minimax")}
                    disabled={
                      blocked || open || !snapshot.secret_status.minimax
                    }
                    onClick={() => {
                      if (
                        savingCount.current ||
                        secretDraft.current.trim() ||
                        Object.keys(errorsRef.current).length
                      )
                        return
                      if (guided) {
                        void playPreview()
                        return
                      }
                      void perform(
                        "test-minimax",
                        () => api.test("minimax"),
                        t("声音配置测试通过")
                      )
                    }}
                  >
                    {guided
                      ? previewing
                        ? t("停止试听")
                        : t("播放试听")
                      : t("测试连接")}
                  </BusyButton>
                  {guided && onContinue && (
                    <Button
                      variant="ghost"
                      disabled={pending.size > 0 || saving > 0}
                      onClick={onContinue}
                    >
                      {continueLabel}
                    </Button>
                  )}
                  {blocked && !open && !pasted && (
                    <p className="form-hint">{t("请先完成保存，再测试。")}</p>
                  )}
                </div>
              </>
            )}
            <p className="form-hint mt-2">
              {guided
                ? t("试听会消耗 MiniMax 语音用量。")
                : t("测试会消耗 MiniMax 语音用量。")}
            </p>
            {!switching && (guided || activeProvider === "minimax") && (
              <>
                {!guided && (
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
                )}
                {editorMounted && panel === "audition" && (
                  <SheetContent
                    className="info-sheet voice-audition-sheet"
                    onCloseAutoFocus={closed}
                  >
                    <SheetHeader>
                      <SheetTitle>{t("试听一句话")}</SheetTitle>
                      <SheetDescription>
                        {t("试听会消耗 MiniMax 语音用量，并遵守当前播报规则。")}
                      </SheetDescription>
                    </SheetHeader>
                    <div className="info-sheet-body">
                      <Field>
                        <FieldLabel htmlFor="voice-sample">
                          {t("试听文本")}
                        </FieldLabel>
                        <Textarea
                          id="voice-sample"
                          value={sample}
                          onChange={(event) => setSample(event.target.value)}
                          rows={5}
                          maxLength={2000}
                        />
                      </Field>
                      {!snapshot.secret_status.minimax && (
                        <Button
                          variant="link"
                          onClick={() => {
                            sheetOrigin.current = null
                            changeOpen(false)
                          }}
                        >
                          {t("先配置 MiniMax 语音服务")}
                        </Button>
                      )}
                      {blocked && (
                        <p className="form-hint">
                          {t("请先完成保存，再试听。")}
                        </p>
                      )}
                      <SampleStatus />
                    </div>
                    <SheetFooter className="voice-audition-actions">
                      <Button
                        variant="outline"
                        onClick={() => changeOpen(false)}
                      >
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
              </>
            )}
          </>
        )}
      </section>
    </Sheet>
  )
}
