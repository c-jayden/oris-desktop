// Configure OpenAI-compatible TTS (/v1/audio/speech) with optional credential reuse from AI summaries.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useRef, useState } from "react"
import { api, type OpenAiVoiceProfile } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import {
  BusyButton,
  ChoiceField,
  NumberField,
  Preference,
  TextField,
} from "./form-controls"
import { FieldGroup } from "@/components/ui/field"

const OPENAI_VOICES = [
  "alloy",
  "ash",
  "ballad",
  "coral",
  "echo",
  "fable",
  "nova",
  "onyx",
  "sage",
  "shimmer",
  "verse",
]

function defaultOpenAiProfile(lang: "zh" | "en"): OpenAiVoiceProfile {
  return lang === "en"
    ? { voice_id: "onyx", speed: 1.0 }
    : { voice_id: "coral", speed: 1.1 }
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

export function OpenAiTtsSettings() {
  useLanguage()
  const { snapshot, perform, pending, saveSettings } = useWorkspace()
  const openai = snapshot.settings.speech.openai ?? {
    base_url: "https://api.openai.com/v1",
    model: "gpt-4o-mini-tts",
    reuse_summary_credentials: false,
    instructions: "",
    profiles: {
      zh: defaultOpenAiProfile("zh"),
      en: defaultOpenAiProfile("en"),
    },
  }
  const activeLang: "zh" | "en" = snapshot.settings.output_language ?? "zh"
  const [editingLang, setEditingLang] = useState<"zh" | "en">(activeLang)
  const [baseUrl, setBaseUrl] = useState(
    openai.base_url ?? "https://api.openai.com/v1"
  )
  const [model, setModel] = useState(openai.model ?? "gpt-4o-mini-tts")
  const [instructions, setInstructions] = useState(openai.instructions ?? "")
  const [profiles, setProfiles] = useState<
    Record<"zh" | "en", OpenAiVoiceProfile>
  >(() => ({
    zh: openai.profiles?.zh ?? defaultOpenAiProfile("zh"),
    en: openai.profiles?.en ?? defaultOpenAiProfile("en"),
  }))
  const [secret, setSecret] = useState("")
  const [formError, setFormError] = useState("")
  const secretRevision = useRef(snapshot.secret_revisions?.tts_openai ?? 0)
  const reuse = Boolean(openai.reuse_summary_credentials)
  const current = profiles[editingLang]
  const origin = snapshot.secret_origins?.tts_openai
  const externalKey = origin === "env" || origin === "process_env"
  const savedOrigin = urlOrigin(openai.base_url ?? "https://api.openai.com/v1")
  const draftOrigin = urlOrigin(baseUrl)
  const originChanged = Boolean(
    savedOrigin && draftOrigin && savedOrigin !== draftOrigin
  )
  const keyOriginMismatch = Boolean(
    !reuse &&
    !externalKey &&
    openai.credential_origin &&
    savedOrigin &&
    openai.credential_origin !== savedOrigin
  )
  const summaryOriginMismatch = Boolean(
    reuse &&
    snapshot.settings.summary.credential_origin &&
    urlOrigin(snapshot.settings.summary.base_url) &&
    snapshot.settings.summary.credential_origin !==
      urlOrigin(snapshot.settings.summary.base_url)
  )
  const keyReady = reuse
    ? snapshot.secret_status.summary && !summaryOriginMismatch
    : Boolean(snapshot.secret_status.tts_openai) && !keyOriginMismatch
  const isPreset = OPENAI_VOICES.includes(current.voice_id)

  const updateProfile = (patch: Partial<OpenAiVoiceProfile>) =>
    setProfiles((prev) => ({
      ...prev,
      [editingLang]: { ...prev[editingLang], ...patch },
    }))

  return (
    <form
      className="flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault()
        setFormError("")
        if (
          !reuse &&
          !externalKey &&
          (originChanged || keyOriginMismatch) &&
          !secret.trim()
        ) {
          setFormError(t("更换服务地址后，请填写新地址对应的 API Key 再保存。"))
          return
        }
        void perform(
          "openai-tts-save",
          async () => {
            const targetBaseUrl = baseUrl.trim()
            await (snapshot.settings_revision === undefined
              ? api.settings({
                  speech: {
                    provider: "openai",
                    openai: {
                      base_url: targetBaseUrl,
                      model: model.trim(),
                      reuse_summary_credentials: reuse,
                      instructions: instructions.trim(),
                      profiles,
                    },
                  },
                })
              : api.settings(
                  {
                    speech: {
                      provider: "openai",
                      openai: {
                        base_url: targetBaseUrl,
                        model: model.trim(),
                        reuse_summary_credentials: reuse,
                        instructions: instructions.trim(),
                        profiles,
                      },
                    },
                  },
                  snapshot.settings_revision
                ))
            if (!reuse && secret.trim()) {
              const expected = secretRevision.current
              const result = await api.secret(
                "tts_openai",
                secret.trim(),
                expected,
                targetBaseUrl
              )
              if (result && secretRevision.current === expected)
                secretRevision.current = result.revision
              setSecret("")
            }
          },
          t("OpenAI 兼容语音设置已保存")
        )
      }}
    >
      <Preference
        label={t("复用 AI 摘要的接口与密钥")}
        description={t(
          "开启后直接使用“AI 摘要”中配置的接口地址与 API Key，适合 OpenAI 官方或兼容中转站。"
        )}
        checked={reuse}
        disabled={pending.has("settings") || pending.has("openai-tts-save")}
        onChange={(value) =>
          void saveSettings({
            speech: {
              openai: { ...openai, reuse_summary_credentials: value },
            },
          })
        }
      />
      <FieldGroup>
        {!reuse && (
          <>
            <TextField
              label={t("请求地址")}
              value={baseUrl}
              onChange={(event) => setBaseUrl(event.target.value)}
              type="url"
              required
              placeholder="https://api.openai.com/v1"
              description={t(
                "填写兼容 /v1/audio/speech 的基础地址，也支持本机服务（如 http://127.0.0.1:8880/v1）。"
              )}
            />
            <TextField
              label="API Key"
              value={secret}
              onChange={(event) => setSecret(event.target.value)}
              disabled={externalKey}
              type="password"
              autoComplete="new-password"
              placeholder={
                snapshot.secret_status.tts_openai
                  ? t("已配置，留空保留现有密钥")
                  : t("粘贴 API Key")
              }
              description={
                externalKey
                  ? t("由外部配置管理，请修改配置后重启。")
                  : undefined
              }
            />
          </>
        )}
        <TextField
          label={t("模型")}
          value={model}
          onChange={(event) => setModel(event.target.value)}
          required
          placeholder="gpt-4o-mini-tts"
          description={t("推荐使用 gpt-4o-mini-tts 或 tts-1，成本更低。")}
        />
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
              onClick={() => setEditingLang(lang)}
            >
              {lang === "zh" ? t("中文") : "English"}
            </button>
          ))}
        </div>
        <ChoiceField
          label={t("内置音色")}
          value={isPreset ? current.voice_id : "__custom__"}
          onChange={(value) => {
            if (value !== "__custom__") updateProfile({ voice_id: value })
          }}
          options={[
            ...OPENAI_VOICES.map((voice) => ({ value: voice, label: voice })),
            { value: "__custom__", label: t("自定义音色名称") },
          ]}
        />
        {!isPreset && (
          <TextField
            label={t("自定义音色名称")}
            value={current.voice_id}
            onChange={(event) =>
              updateProfile({ voice_id: event.target.value })
            }
            required
          />
        )}
        <NumberField
          label={t("语速")}
          value={current.speed}
          onValueChange={(speed) => updateProfile({ speed })}
          min={0.25}
          max={4}
          step={0.05}
          precision={2}
          required
          description={
            editingLang === "en"
              ? t("OpenAI 兼容语速范围 0.25–4.0，英文推荐 1.0")
              : t("OpenAI 兼容语速范围 0.25–4.0，中文推荐 1.1")
          }
        />
        {model.includes("4o-mini-tts") && (
          <TextField
            label={t("播报风格提示（可选）")}
            value={instructions}
            onChange={(event) => setInstructions(event.target.value)}
            maxLength={500}
            placeholder={t("例如：语气温和、清晰克制，像桌面助理汇报。")}
          />
        )}
      </FieldGroup>
      <div className="form-footer">
        <BusyButton type="submit" busy={pending.has("openai-tts-save")}>
          {t("保存 OpenAI 语音设置")}
        </BusyButton>
        <BusyButton
          type="button"
          variant="outline"
          busy={pending.has("test-openai-tts")}
          disabled={!keyReady || pending.has("openai-tts-save")}
          onClick={() =>
            void perform(
              "test-openai-tts",
              () => api.test("tts_openai"),
              t("OpenAI 兼容语音测试通过")
            )
          }
        >
          {t("测试连接")}
        </BusyButton>
      </div>
      {formError && (
        <p className="form-hint text-destructive" role="alert">
          {formError}
        </p>
      )}
      {keyOriginMismatch && (
        <p className="form-hint text-destructive" role="alert">
          {t(
            "服务地址已变更，旧 API Key 已停止发送到新地址，请填写并保存新地址对应的 API Key。"
          )}
        </p>
      )}
      {summaryOriginMismatch && (
        <p className="form-hint text-destructive" role="alert">
          {t(
            "AI 摘要服务地址已变更，请先在“AI 摘要”中重新保存对应的新 API Key。"
          )}
        </p>
      )}
      {reuse && !snapshot.secret_status.summary && (
        <p className="form-hint text-destructive">
          {systemText(t("尚未配置 AI 摘要 API Key，请先在“AI 摘要”中填写。"))}
        </p>
      )}
    </form>
  )
}
