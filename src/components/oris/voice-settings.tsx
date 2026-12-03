import {
  keyPage,
  minimaxSite,
  minimaxCredentialSlot,
  minimaxOrigin,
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
import { getTtsProvider } from "./tts-providers/registry"
import { OutputCaptionControls } from "./tts-providers/output-caption-controls"
import { AuditionSheet } from "./tts-providers/audition-sheet"
import { MinimaxKeyField } from "./tts-providers/minimax-key-field"
import {
  VoiceSaveStatus,
  type VoiceSaveKind as SaveKind,
} from "./tts-providers/voice-save-status"
import { BusyButton } from "./form-controls"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Button } from "@/components/ui/button"
import { Sheet } from "@/components/ui/sheet"
import { FieldGroup } from "@/components/ui/field"
import { SlidersHorizontal } from "lucide-react"

type VoiceSettingsProps = {
  guideStep?: string
  guided?: boolean
  onContinue?: () => void
}
export function VoiceSettings(props: VoiceSettingsProps = {}) {
  const { snapshot } = useWorkspace()
  return (
    <VoiceSettingsForm
      key={JSON.stringify([
        snapshot.settings.speech.base_url,
        snapshot.settings.speech.original_endpoint ??
          snapshot.settings.speech.base_url,
      ])}
      {...props}
    />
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
  const providerDescriptor = getTtsProvider(speech.provider)
  const activeProvider: SpeechProvider = providerDescriptor.id
  const customProviderPanel = !guided
    ? providerDescriptor.renderPanel?.()
    : null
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
  const endpointForSite = (option: MiniMaxSite) =>
    option === originalSite || option === "custom"
      ? original
      : siteEndpoints[option]
  const endpoint = switching ? endpointForSite(site) : speech.base_url
  const destination = minimaxOrigin(endpoint)
  const activeSlot = minimaxCredentialSlot(speech.base_url, original)
  const targetSlot = minimaxCredentialSlot(endpoint, original)
  const candidate = snapshot.minimax_credentials?.[targetSlot]
  const configured = Boolean(
    destination &&
    (candidate
      ? candidate.configured &&
        (!candidate.destination_origin ||
          candidate.destination_origin === destination)
      : !switching &&
        !snapshot.minimax_credentials &&
        snapshot.secret_status.minimax)
  )
  const activeRevision =
    snapshot.minimax_credentials?.[activeSlot]?.revision ??
    snapshot.secret_revisions?.minimax ??
    0
  const [pasted, setPasted] = useState(false)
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
        candidateRevision ?? candidate?.revision ?? 0,
        endpoint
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
    setPasted(false)
    selectSite(option)
    if (option === activeSite) return
    const next = endpointForSite(option)
    const info =
      snapshot.minimax_credentials?.[minimaxCredentialSlot(next, original)]
    if (
      !info?.configured ||
      !info.verified ||
      (info.destination_origin &&
        info.destination_origin !== minimaxOrigin(next))
    )
      return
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
  const keyRevision = useRef(activeRevision)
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
  const origin =
    candidate?.origin ??
    (switching ? undefined : snapshot.secret_origins?.minimax)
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
    setPasted(fromPaste)
    setPasteHint("")
    if (switching) {
      setCandidateRevision(candidateRevision ?? candidate?.revision ?? 0)
      setCandidateKey(value)
      return
    }
    if (!secretDraft.current)
      keyRevision.current = Math.max(keyRevision.current, activeRevision)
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
        const result = await api.secret(
          activeSlot,
          value,
          expected,
          speech.base_url
        )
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
              <OutputCaptionControls
                output={output}
                outputOptions={outputOptions}
                onOutputChange={(value) => {
                  setOutput(value)
                  void enqueue("output", () =>
                    api.settings({ output_device: value })
                  )
                }}
                deviceError={deviceError}
                platform={
                  typeof snapshot.capabilities?.platform === "string"
                    ? snapshot.capabilities.platform
                    : undefined
                }
                duckOtherAudio={snapshot.settings.duck_other_audio ?? false}
                requireHeadphones={
                  snapshot.settings.require_headphones ?? false
                }
                captionMode={captionMode}
                activeProvider={activeProvider}
                busySettings={pending.has("settings")}
                busyOutput={pending.has("test-minimax")}
                busyProvider={saving > 0 || pending.has("test-minimax")}
                onSaveSettings={(patch) => void saveSettings(patch)}
              />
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
          {customProviderPanel ?? (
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
                    key={`${editingLang}:${snapshot.settings.speech.base_url}:${origin}:${configured}:${voiceRevision}`}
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
                    configured={configured}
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
              <MinimaxKeyField
                site={site}
                switching={switching}
                guided={guided}
                externalKey={externalKey}
                destination={destination}
                canRestore={targetSlot === "minimax"}
                origin={origin}
                configured={configured}
                hasConfiguration={Boolean(snapshot.configuration)}
                platform={
                  typeof snapshot.capabilities?.platform === "string"
                    ? snapshot.capabilities.platform
                    : undefined
                }
                consoleLink={consoleLink}
                value={switching ? candidateKey : secret}
                secret={secret}
                hasPasted={pasted}
                pasteHint={pasteHint}
                saving={saving > 0}
                busyTest={pending.has("test-minimax")}
                busySite={pending.has("minimax-site")}
                busySiteKey={pending.has("minimax-site-key")}
                busyConsole={pending.has("minimax-console")}
                busyAuthorize={pending.has("secret:minimax")}
                onSetPasteHint={setPasteHint}
                onEditKey={editKey}
                onSaveKey={saveKey}
                onSaveCandidate={(next) => void saveCandidate(next)}
                onOpenConsole={() =>
                  void perform("minimax-console", () =>
                    api.openExternalLink(consoleLink)
                  )
                }
                onAuthorize={() => {
                  void perform("secret:minimax", () =>
                    api.authorizeSecret("minimax")
                  ).then((ok) => {
                    if (ok) setVoiceRevision((n) => n + 1)
                  })
                }}
              />
            </>
          )}
        </FieldGroup>
        {(guided || activeProvider === "minimax") && (
          <>
            {switching ? (
              <div className="form-footer">
                <BusyButton
                  busy={pending.has("minimax-site")}
                  disabled={!previewing && !candidateKey.trim() && !configured}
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
                <VoiceSaveStatus
                  saving={saving > 0}
                  hasPasted={pasted}
                  errors={errors}
                  onRetry={(kind) => {
                    if (kind === "key") saveKey()
                    else if (kind === "voice")
                      void enqueue("voice", () =>
                        editingLang === activeLanguage
                          ? api.settings({ speech: { voice_id: voice } })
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
                  onDiscard={() => {
                    setVoiceDrafts({})
                    setOutput(snapshot.settings.output_device)
                    secretDraft.current = ""
                    keyRevision.current = Math.max(
                      keyRevision.current,
                      activeRevision
                    )
                    setSecret("")
                    setPasted(false)
                    updateErrors({})
                    setVoiceRevision((n) => n + 1)
                  }}
                />
                <div className="form-footer">
                  <BusyButton
                    variant={guided ? "default" : "outline"}
                    busy={pending.has("test-minimax")}
                    disabled={blocked || open || !configured}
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
                  <AuditionSheet
                    sample={sample}
                    onSampleChange={setSample}
                    configured={configured}
                    blocked={blocked}
                    sampleActive={Boolean(sampleActive)}
                    busy={pending.has("sample")}
                    onConfigureMiniMax={() => {
                      sheetOrigin.current = null
                      changeOpen(false)
                    }}
                    onClose={() => changeOpen(false)}
                    onClosed={closed}
                    onSubmit={() => {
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
                  />
                )}
              </>
            )}
          </>
        )}
      </section>
    </Sheet>
  )
}
