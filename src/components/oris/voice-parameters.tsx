// Edit speech parameters and pronunciation entries in a draft that the parent commits.
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { useRef, useState } from "react"
import type { Settings, SettingsPatch } from "@/lib/api"
import {
  pronunciationEntries,
  pronunciationValues,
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
import { BusyButton, NumberField, TextField } from "./form-controls"
import { Plus, Trash2 } from "lucide-react"

export function VoiceParameters({
  speech,
  revision,
  saving,
  save,
  close,
  closed,
}: {
  speech: Settings["speech"]
  saving: boolean
  revision?: number
  save: (patch: SettingsPatch, revision?: number) => Promise<boolean>
  close: () => void
  closed: (event: Event) => void
}) {
  useLanguage()

  const [draft, setDraft] = useState(speech)
  const [draftRevision] = useState(revision)
  const [entries, setEntries] = useState(() =>
    pronunciationEntries(speech.pronunciation_dict?.tone ?? [])
  )
  const nextId = useRef(entries.length)
  const [error, setError] = useState("")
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
            const tone = pronunciationValues(entries)
            setError("")
            const { base_url, model, speed, pitch, volume } = draft
            if (
              await save(
                {
                  speech: {
                    base_url,
                    model,
                    speed,
                    pitch,
                    volume,
                    pronunciation_dict: { tone },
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
            <div className="form-columns">
              <NumberField
                label={t("语速")}
                value={draft.speed}
                onValueChange={(speed) => setDraft({ ...draft, speed })}
                min={0.5}
                max={2}
                step={0.05}
                precision={2}
                required
                disabled={saving}
                description={t("1.0 为正常语速")}
              />
              <NumberField
                label={t("音调")}
                value={draft.pitch}
                onValueChange={(pitch) => setDraft({ ...draft, pitch })}
                min={-12}
                max={12}
                step={1}
                required
                disabled={saving}
                description={t("负数更低沉")}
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
                      { id: nextId.current++, word: "", pronunciation: "" },
                    ])
                  }
                >
                  <Plus data-icon="inline-start" />
                  {t("添加词语")}
                </Button>
              </div>
              {!entries.length && (
                <p className="form-hint">
                  {t("为词语指定读法，例如 ORIS → Oris。")}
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
