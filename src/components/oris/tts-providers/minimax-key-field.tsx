import { api } from "@/lib/api"
import { t } from "@/lib/i18n"
import type { MiniMaxSite } from "@/lib/minimax-sites"
import { Button } from "@/components/ui/button"
import { BusyButton, TextField } from "../form-controls"
import { ExternalLink } from "lucide-react"

type CandidateInfo = {
  configured?: boolean
  origin?: string | null
  revision?: number
}

type Props = {
  site: MiniMaxSite
  switching: boolean
  guided: boolean
  externalKey: boolean
  candidate?: CandidateInfo | null
  origin?: string | null
  configured: boolean
  hasConfiguration: boolean
  platform?: string
  consoleLink: string
  value: string
  secret: string
  hasPasted: boolean
  pasteHint: string
  saving: boolean
  busyTest: boolean
  busySite: boolean
  busySiteKey: boolean
  busyConsole: boolean
  busyAuthorize: boolean
  onSetPasteHint: (hint: string) => void
  onEditKey: (value: string, fromPaste?: boolean) => void
  onSaveKey: () => void
  onSaveCandidate: (value?: string) => void
  onOpenConsole: () => void
  onAuthorize: () => void
}

export function MinimaxKeyField({
  site,
  switching,
  guided,
  externalKey,
  candidate,
  origin,
  configured,
  hasConfiguration,
  platform,
  consoleLink,
  value,
  secret,
  hasPasted,
  pasteHint,
  saving,
  busyTest,
  busySite,
  busySiteKey,
  busyConsole,
  busyAuthorize,
  onSetPasteHint,
  onEditKey,
  onSaveKey,
  onSaveCandidate,
  onOpenConsole,
  onAuthorize,
}: Props) {
  return (
    <>
      <TextField
        key={site}
        label="API Key"
        inputAction={
          <Button
            type="button"
            variant="outline"
            disabled={
              (switching ? candidate?.origin === "process_env" : externalKey) ||
              saving ||
              busyTest ||
              busySite
            }
            onClick={async (event) => {
              const input =
                event.currentTarget.parentElement?.querySelector("input")
              input?.focus()
              try {
                if (platform === "macos") {
                  await api.pasteIntoKeyField()
                  return
                }
                const text = (await navigator.clipboard.readText()).trim()
                if (!input?.isConnected || input.disabled) return
                if (!text || /[\r\n]/.test(text)) {
                  onSetPasteHint(t("请只复制一行 API Key。"))
                  return
                }
                onEditKey(text, true)
                if (switching) onSaveCandidate(text)
                else onSaveKey()
              } catch {
                if (input?.isConnected)
                  onSetPasteHint(
                    platform === "macos"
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
              aria-disabled={busyConsole}
              onClick={(event) => {
                event.preventDefault()
                if (!busyConsole) onOpenConsole()
              }}
            >
              {t("获取密钥")}
              <ExternalLink data-icon="inline-end" />
            </a>
          </Button>
        }
        value={value}
        type="password"
        autoComplete="new-password"
        disabled={
          (switching ? candidate?.origin === "process_env" : externalKey) ||
          busyTest ||
          busySite ||
          busySiteKey
        }
        placeholder={
          switching
            ? candidate?.configured
              ? t("已配置，留空不修改")
              : t("粘贴 API Key")
            : origin === "unavailable" || origin === "legacy_pending"
              ? t("已保存的密钥暂不可读")
              : configured
                ? t("已配置，留空不修改")
                : t("粘贴 API Key")
        }
        description={
          switching
            ? undefined
            : externalKey
              ? t("由外部配置管理，请修改配置后重启。")
              : guided
                ? secret && !hasPasted
                  ? t("按回车保存")
                  : undefined
                : t("输入后离开此框即可保存。")
        }
        onPaste={(event) => {
          const text = event.clipboardData.getData("text/plain").trim()
          event.preventDefault()
          if (!text || /[\r\n]/.test(text)) {
            onSetPasteHint(t("请只复制一行 API Key。"))
            return
          }
          onEditKey(text, true)
          if (switching) onSaveCandidate(text)
          else onSaveKey()
        }}
        onChange={(event) => onEditKey(event.target.value)}
        onBlur={() => (switching ? onSaveCandidate() : onSaveKey())}
        onKeyDown={(event) => {
          if (event.key === "Enter") {
            event.preventDefault()
            if (switching) onSaveCandidate()
            else onSaveKey()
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
            busy={busyAuthorize}
            onClick={onAuthorize}
          >
            {hasConfiguration ? t("迁移旧密钥") : t("恢复系统凭据库访问")}
          </BusyButton>
        )}
    </>
  )
}
