// Edit speech parameters and pronunciation entries in a draft that the parent commits.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useRef, useState } from "react"
import type {
  PronunciationScope,
  Settings,
  SettingsPatch,
  SpeechProfile,
} from "@/lib/api"
import {
  pronunciationEntries,
  pronunciationRules,
} from "@/lib/pronunciation-entries"
import { errorText } from "@/lib/presentation"
import {
  SheetContent,
  SheetHeader,
  SheetTitle,
  SheetDescription,
  SheetFooter,
} from "@/components/ui/sheet"
import { FieldGroup } from "@/components/ui/field"
import { Button } from "@/components/ui/button"
import {
  BusyButton,
  ChoiceField,
  NumberField,
  TextField,
} from "./form-controls"
import { Plus, Trash2 } from "lucide-react"

function defaultProfile(language: "zh" | "en"): SpeechProfile {
  return language === "en"
    ? { voice_id: "English_Trustworthy_Man", speed: 1.0, pitch: -2 }
    : { voice_id: "Chinese (Mandarin)_Gentleman", speed: 1.1, pitch: 0 }
}

function resolveProfiles(
  speech: Settings["speech"],
  activeLanguage: "zh" | "en"
): Record<"zh" | "en", SpeechProfile> {
  const active: SpeechProfile = {
    voice_id: speech.voice_id,
    speed: speech.speed,
    pitch: speech.pitch,
  }
  const zh =
    activeLanguage === "zh"
      ? active
      : (speech.profiles?.zh ?? defaultProfile("zh"))
  const en =
    activeLanguage === "en"
      ? active
      : (speech.profiles?.en ?? defaultProfile("en"))
  return { zh, en }
}

export function VoiceParameters({
  speech,
  activeLanguage,
  initialLanguage,
  revision,
  saving,
  save,
  close,
  closed,
}: {
  speech: Settings["speech"]
  activeLanguage: "zh" | "en"
  initialLanguage?: "zh" | "en"
  saving: boolean
  revision?: number
  save: (patch: SettingsPatch, revision?: number) => Promise<boolean>
  close: () => void
  closed: (event: Event) => void
}) {
  useLanguage()

  const [draft, setDraft] = useState(speech)
  const [profileLang, setProfileLang] = useState<"zh" | "en">(
    initialLanguage ?? activeLanguage
  )
  const [profiles, setProfiles] = useState<Record<"zh" | "en", SpeechProfile>>(
    () => resolveProfiles(speech, activeLanguage)
  )
  const [draftRevision] = useState(revision)
  const [entries, setEntries] = useState(() =>
    pronunciationEntries(speech.pronunciation_dict)
  )
  const nextId = useRef(entries.length)
  const [error, setError] = useState("")
  const currentProfile = profiles[profileLang]
  const updateProfile = (patch: Partial<SpeechProfile>) =>
    setProfiles((prev) => ({
      ...prev,
      [profileLang]: { ...prev[profileLang], ...patch },
    }))
  return (
    <SheetContent
      className="info-sheet voice-parameters-sheet"
      showCloseButton={!saving}
      onCloseAutoFocus={closed}
    >
      <SheetHeader>
        <SheetTitle>{t("声音参数")}</SheetTitle>
        <SheetDescription className="sr-only">
          {t("调整合成效果与发音。")}
        </SheetDescription>
      </SheetHeader>
      <form
        className="voice-parameters-form"
        onSubmit={async (event) => {
          event.preventDefault()
          if (saving) return
          try {
            const rules = pronunciationRules(entries)
            setError("")
            const { base_url, model, volume } = draft
            const activeProfile = profiles[activeLanguage]
            if (
              await save(
                {
                  speech: {
                    base_url,
                    model,
                    speed: activeProfile.speed,
                    pitch: activeProfile.pitch,
                    volume,
                    profiles,
                    pronunciation_dict: { tone: [], rules },
                  },
                },
                draftRevision
              )
            )
              close()
            else setError(t("保存未完成，草稿已保留，请重试。"))
          } catch (reason) {
            setError(errorText(reason))
          }
        }}
      >
        <div className="info-sheet-body">
          <FieldGroup>
            <TextField
              label={t("请求地址")}
              value={draft.base_url}
              onChange={(e) => setDraft({ ...draft, base_url: e.target.value })}
              type="url"
              required
              disabled={saving}
            />
            <TextField
              label={t("模型")}
              value={draft.model}
              onChange={(e) => setDraft({ ...draft, model: e.target.value })}
              required
              disabled={saving}
            />
            <div
              className="minimax-sites"
              role="group"
              aria-label={t("按语言配置语速与音调")}
            >
              <span>{t("参数语言")}</span>
              {(["zh", "en"] as const).map((lang) => (
                <button
                  key={lang}
                  type="button"
                  aria-pressed={profileLang === lang}
                  disabled={saving}
                  onClick={() => setProfileLang(lang)}
                >
                  {lang === "zh" ? t("中文") : "English"}
                </button>
              ))}
            </div>
            <div className="form-columns">
              <NumberField
                label={t("语速")}
                value={currentProfile.speed}
                onValueChange={(speed) => updateProfile({ speed })}
                min={0.5}
                max={2}
                step={0.05}
                precision={2}
                required
                disabled={saving}
                description={
                  profileLang === "en"
                    ? t("英文推荐 1.0，不显急促")
                    : t("中文推荐 1.1，自然不拖沓")
                }
              />
              <NumberField
                label={t("音调")}
                value={currentProfile.pitch}
                onValueChange={(pitch) => updateProfile({ pitch })}
                min={-12}
                max={12}
                step={1}
                required
                disabled={saving}
                description={
                  profileLang === "en"
                    ? t("英文推荐 -2，更显沉稳")
                    : t("中文推荐 0，负数更低沉")
                }
              />
            </div>
            <NumberField
              label={t("播放音量")}
              value={draft.volume}
              onValueChange={(volume) => setDraft({ ...draft, volume })}
              min={0}
              max={1}
              step={0.1}
              precision={1}
              required
              disabled={saving}
              description={t("0 为静音，1 为最大音量")}
            />
            <section
              className="pronunciation-editor"
              aria-label={t("发音词典")}
            >
              <div className="flex items-center justify-between gap-3">
                <h3 className="section-heading">{t("发音词典")}</h3>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  disabled={saving || entries.length >= 100}
                  onClick={() =>
                    setEntries([
                      ...entries,
                      {
                        id: nextId.current++,
                        word: "",
                        pronunciation: "",
                        scope: "all",
                      },
                    ])
                  }
                >
                  <Plus data-icon="inline-start" />
                  {t("添加词语")}
                </Button>
              </div>
              {!entries.length && (
                <p className="form-hint">
                  {t("为词语指定读法，默认中英文通用，可按需限定单一语言。")}
                </p>
              )}
              {entries.map((entry, index) => (
                <div className="pronunciation-row" key={entry.id}>
                  <TextField
                    label={t("词语 {0}", [index + 1])}
                    value={entry.word}
                    disabled={saving}
                    onChange={(e) =>
                      setEntries((rows) =>
                        rows.map((row) =>
                          row.id === entry.id
                            ? { ...row, word: e.target.value }
                            : row
                        )
                      )
                    }
                    placeholder="ORIS"
                  />
                  <TextField
                    label={t("发音 {0}", [index + 1])}
                    value={entry.pronunciation}
                    disabled={saving}
                    onChange={(e) =>
                      setEntries((rows) =>
                        rows.map((row) =>
                          row.id === entry.id
                            ? { ...row, pronunciation: e.target.value }
                            : row
                        )
                      )
                    }
                    placeholder="Oris"
                  />
                  <ChoiceField
                    label={t("范围 {0}", [index + 1])}
                    value={entry.scope}
                    disabled={saving}
                    onChange={(value) =>
                      setEntries((rows) =>
                        rows.map((row) =>
                          row.id === entry.id
                            ? { ...row, scope: value as PronunciationScope }
                            : row
                        )
                      )
                    }
                    options={[
                      { value: "all", label: t("通用") },
                      { value: "zh", label: t("仅中文") },
                      { value: "en", label: t("仅英文") },
                    ]}
                  />
                  <Button
                    type="button"
                    size="icon-sm"
                    variant="ghost"
                    aria-label={t("删除词语 {0}", [index + 1])}
                    disabled={saving}
                    onClick={() =>
                      setEntries((rows) =>
                        rows.filter((row) => row.id !== entry.id)
                      )
                    }
                  >
                    <Trash2 />
                  </Button>
                </div>
              ))}
            </section>
            {error && (
              <p className="form-hint text-destructive" role="alert">
                {systemText(error)}
              </p>
            )}
          </FieldGroup>
        </div>
        <SheetFooter>
          <Button
            type="button"
            variant="outline"
            disabled={saving}
            onClick={close}
          >
            {t("取消")}
          </Button>
          <BusyButton type="submit" busy={saving}>
            {t("保存声音参数")}
          </BusyButton>
        </SheetFooter>
      </form>
    </SheetContent>
  )
}
