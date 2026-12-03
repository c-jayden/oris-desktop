import { NotificationOptions } from "@/components/oris/notification-options"
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Create and edit message sources: notifications, email, and external requests.
import { AppPicker } from "@/components/oris/app-picker"
import { MailConnectionFields } from "@/components/oris/source-editor/mail-connection-fields"
import { SourceFilterFields } from "@/components/oris/source-editor/source-filter-fields"
import {
  BusyButton,
  NumberField,
  Preference,
  TextField,
} from "@/components/oris/form-controls"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { FieldGroup } from "@/components/ui/field"
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { api, type Source, type SourceKind } from "@/lib/api"
import { revealInvalidField } from "@/lib/editor-tabs"
import { mailDraftId as createMailDraftId } from "@/lib/mail-draft-id"
import { errorText } from "@/lib/presentation"
import { useWorkspace } from "@/lib/workspace"
import { useRef, useState, type FormEvent } from "react"

const kindLabels: Record<SourceKind, string> = {
  get webhook() {
    return t("外部请求")
  },
  get mail() {
    return t("邮箱")
  },
  get notification() {
    return t("系统通知")
  },
  get sms() {
    return t("短信")
  },
}
const configString = (source: Source | null, key: string, fallback = "") => {
  const value = source?.config[key]
  return typeof value === "string" ? value : fallback
}
const configKeywords = (source: Source | null, key: string) => {
  const value = source?.config[key]
  return Array.isArray(value)
    ? value
        .filter((word): word is string => typeof word === "string")
        .join("，")
    : ""
}

// Build one source configuration form, with fields based on its source type.
export function SourceEditor({
  source,
  kind,
  open,
  onClose,
  onToken,
}: {
  source: Source | null
  kind: SourceKind
  open: boolean
  onClose: () => void
  onToken: (token: string) => void
}) {
  useLanguage()

  const { snapshot, perform, pending } = useWorkspace()
  const origin = useRef<HTMLElement | null>(
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  )
  const tokenAfterClose = useRef<string | null>(null)
  const [closing, setClosing] = useState(false)
  const close = () => setClosing(true)
  const [editorSection, setEditorSection] = useState(
    kind === "notification" && source ? "speech" : "basic"
  )
  const [invalid, setInvalid] = useState(false)
  const [mailDraftId] = useState(() => source?.id || createMailDraftId())
  const [mailBusy, setMailBusy] = useState(false)
  const [mailResult, setMailResult] = useState<{
    success: boolean
    message: string
  } | null>(null)
  const draftSource = useRef(source)
  const draftRevision = useRef(source?.revision ?? 0)
  const draftToken = useRef<string | null>(null)
  const [name, setName] = useState(source?.name || "")
  const [enabled, setEnabled] = useState(source?.enabled ?? true)
  const [senderOnly, setSenderOnly] = useState(
    source?.config.sender_only === true
  )
  const [summary, setSummary] = useState(
    source?.summary_enabled ?? (kind !== "notification" && kind !== "webhook")
  )
  const [debounce, setDebounce] = useState(
    source?.config.debounce_enabled === true ||
      (kind === "notification" && source?.config.debounce_enabled !== false)
  )
  const [debounceSeconds, setDebounceSeconds] = useState(
    Number(
      source?.config.debounce_seconds ?? (kind === "notification" ? 30 : 5)
    )
  )
  const [host, setHost] = useState(configString(source, "host"))
  const [port, setPort] = useState(Number(source?.config.port || 993))
  const [username, setUsername] = useState(configString(source, "username"))
  const [mailbox, setMailbox] = useState(
    configString(source, "mailbox", "INBOX")
  )
  const [authMode, setAuthMode] = useState<"password" | "xoauth2">(
    configString(source, "auth_mode").toLowerCase() === "xoauth2"
      ? "xoauth2"
      : "password"
  )
  const [secretEnv, setSecretEnv] = useState(configString(source, "secret_env"))
  const [password, setPassword] = useState("")
  const [credentialMode, setCredentialMode] = useState(
    source?.config.credential_mode === "managed"
      ? "keychain"
      : secretEnv
        ? "env"
        : "keychain"
  )
  const [includeKeywords, setIncludeKeywords] = useState(
    configKeywords(source, "include_keywords")
  )
  const [excludeKeywords, setExcludeKeywords] = useState(
    configKeywords(source, "exclude_keywords")
  )
  const [urgentKeywords, setUrgentKeywords] = useState(
    configKeywords(source, "urgent_keywords")
  )
  const [vipSenders, setVipSenders] = useState(
    configKeywords(source, "vip_senders")
  )
  const [mutedSenders, setMutedSenders] = useState(
    configKeywords(source, "muted_senders")
  )
  const [vipBypassQuiet, setVipBypassQuiet] = useState(
    source?.config.vip_bypass_quiet === true
  )
  const [bundleId, setBundleId] = useState(configString(source, "bundle_id"))
  const [selectedApps, setSelectedApps] = useState<string[]>([])
  const mailAction = async (save: boolean) => {
    if (mailBusy) return
    if (!username.trim()) {
      setEditorSection("basic")
      setInvalid(true)
      return
    }
    if (!host.trim()) {
      setEditorSection("connection")
      setInvalid(true)
      return
    }
    if (!mailbox.trim()) {
      setEditorSection("advanced")
      setInvalid(true)
      return
    }
    const words = (text: string) =>
      text
        .split(/[,，\n]/)
        .map((s) => s.trim())
        .filter(Boolean)
    const draft: Source = {
      revision: draftRevision.current,
      id: mailDraftId,
      name: name.trim() || username.trim().slice(0, 80),
      kind: "mail",
      enabled,
      sensitivity: "normal",
      summary_enabled: summary,
      token_hint: null,
      created_at: source?.created_at ?? Date.now(),
      config: {
        id: mailDraftId,
        host: host.trim(),
        port,
        username: username.trim(),
        mailbox: mailbox.trim(),
        auth_mode: authMode === "xoauth2" ? "xoauth2" : "",
        credential_mode: credentialMode === "env" ? "reference" : "managed",
        secret_env: credentialMode === "env" ? secretEnv.trim() : "",
        include_keywords: words(includeKeywords),
        exclude_keywords: words(excludeKeywords),
        urgent_keywords: words(urgentKeywords),
        vip_senders: words(vipSenders),
        muted_senders: words(mutedSenders),
        vip_bypass_quiet: vipBypassQuiet,
      },
    }
    setMailBusy(true)
    setMailResult(null)
    try {
      const result = await api.mailSetup(
        draft,
        credentialMode === "env" ? "" : password,
        save
      )
      setMailResult({
        success: result.success,
        message:
          !save && result.success
            ? t("草稿只读测试成功，尚未保存或切换采集配置。")
            : result.message,
      })
      if (result.activated) {
        setPassword("")
        await perform(
          "source-save",
          async () => {},
          t("邮箱配置已保存并通过只读验证")
        )
        close()
      }
    } catch (error) {
      setMailResult({
        success: false,
        message: t("操作未完成，当前连接未切换。{0}", [errorText(error)]),
      })
    } finally {
      setMailBusy(false)
    }
  }
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (kind === "mail") {
      await mailAction(true)
      return
    }
    if (kind === "notification") {
      const ids = source ? [bundleId].filter(Boolean) : selectedApps
      if (!ids.length) return
      const words = (value: string) =>
        value
          .split(/[,，\n]/)
          .map((word) => word.trim())
          .filter(Boolean)
      const includeList = words(includeKeywords)
      const excludeList = words(excludeKeywords)
      const urgentList = words(urgentKeywords)
      const vipList = words(vipSenders)
      const mutedList = words(mutedSenders)
      const hadKey = (key: string) =>
        Array.isArray(source?.config[key]) &&
        (source?.config[key] as unknown[]).length > 0
      const options: Record<string, unknown> = {
        summary_enabled: summary,
        sender_only: senderOnly,
        debounce_enabled: debounce,
        debounce_seconds: debounceSeconds,
      }
      if (includeList.length || hadKey("include_keywords"))
        options.include_keywords = includeList
      if (excludeList.length || hadKey("exclude_keywords"))
        options.exclude_keywords = excludeList
      if (urgentList.length || hadKey("urgent_keywords"))
        options.urgent_keywords = urgentList
      if (vipList.length || hadKey("vip_senders")) options.vip_senders = vipList
      if (mutedList.length || hadKey("muted_senders"))
        options.muted_senders = mutedList
      if (vipBypassQuiet || source?.config.vip_bypass_quiet === true)
        options.vip_bypass_quiet = vipBypassQuiet
      const ok = await perform(
        "source-save",
        () =>
          api.saveNotificationApps(
            ids,
            source?.id ?? null,
            source ? draftRevision.current : undefined,
            options as Parameters<typeof api.saveNotificationApps>[3]
          ),
        source ? t("通知应用已更新") : t("通知应用已添加")
      )
      if (ok) close()
      return
    }
    const resolvedName = name.trim()
    const ok = await perform(
      "source-save",
      async () => {
        let saved = draftSource.current
        if (!saved) {
          const created = await api.createSource(resolvedName, kind)
          saved = created.source
          draftSource.current = saved
          draftToken.current = created.token
        }
        const keywords = (value: string) =>
          value
            .split(/[,，\n]/)
            .map((word) => word.trim())
            .filter(Boolean)
        const config: Record<string, unknown> = {
          ...saved.config,
          include_keywords: keywords(includeKeywords),
          exclude_keywords: keywords(excludeKeywords),
          urgent_keywords: keywords(urgentKeywords),
          vip_senders: keywords(vipSenders),
          muted_senders: keywords(mutedSenders),
          vip_bypass_quiet: vipBypassQuiet,
          debounce_enabled: debounce,
          debounce_seconds: debounceSeconds,
        }
        await api.saveSource({
          ...saved,
          name: resolvedName,
          enabled,
          sensitivity: "normal",
          summary_enabled: summary,
          config,
        })
      },
      t("消息来源已保存")
    )
    if (ok) {
      setPassword("")
      close()
      if (draftToken.current) tokenAfterClose.current = draftToken.current
    }
  }
  return (
    <Dialog
      open={open && !closing}
      onOpenChange={(value) => {
        if (!value && !pending.has("source-save") && !mailBusy) close()
      }}
    >
      <DialogContent
        className="mail-source-dialog sm:max-w-xl"
        onCloseAutoFocus={(event) => {
          event.preventDefault()
          origin.current?.focus()
          onClose()
          if (tokenAfterClose.current) onToken(tokenAfterClose.current)
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {source
              ? t("编辑{0}", [kindLabels[kind]])
              : t("添加{0}", [kindLabels[kind]])}
          </DialogTitle>
          <DialogDescription>
            {kind === "mail"
              ? t("仅接收连接之后的新邮件，不标记已读，不发送邮件。")
              : kind === "notification"
                ? t("只接收指定应用的通知，能否读取取决于系统版本与权限。")
                : t("为外部请求来源创建独立入口和访问令牌。")}
          </DialogDescription>
        </DialogHeader>
        <form
          onChangeCapture={() => {
            if (!mailBusy) setMailResult(null)
          }}
          onInvalidCapture={(event) => {
            setInvalid(true)
            revealInvalidField(event, setEditorSection)
          }}
          onSubmit={(event) => {
            void submit(event)
          }}
        >
          <div className="dialog-form">
            <fieldset
              disabled={mailBusy || pending.has("source-save")}
              className="m-0 min-w-0 border-0 p-0"
            >
              <Tabs
                className="editor-tabs"
                value={editorSection}
                onValueChange={setEditorSection}
              >
                <TabsList variant="line" aria-label={t("来源设置")}>
                  <TabsTrigger
                    value="basic"
                    id="source-basic-tab"
                    aria-controls="source-basic-panel"
                  >
                    {kind === "notification" ? t("应用选择") : t("基本设置")}
                  </TabsTrigger>
                  {kind === "mail" && (
                    <TabsTrigger
                      value="connection"
                      id="source-connection-tab"
                      aria-controls="source-connection-panel"
                    >
                      {t("连接")}
                    </TabsTrigger>
                  )}
                  {kind === "notification" ? (
                    <>
                      <TabsTrigger
                        value="speech"
                        id="source-speech-tab"
                        aria-controls="source-speech-panel"
                      >
                        {t("播报设置")}
                      </TabsTrigger>
                      <TabsTrigger
                        value="advanced"
                        id="source-advanced-tab"
                        aria-controls="source-advanced-panel"
                      >
                        {t("筛选与 VIP")}
                      </TabsTrigger>
                    </>
                  ) : (
                    <TabsTrigger
                      value="advanced"
                      id="source-advanced-tab"
                      aria-controls="source-advanced-panel"
                    >
                      {kind === "mail" ? t("收取与筛选") : t("消息筛选")}
                    </TabsTrigger>
                  )}
                </TabsList>
                {invalid && (
                  <p className="form-hint" role="alert">
                    {t("请检查当前页中未填写或超出范围的项目。")}
                  </p>
                )}
                <FieldGroup>
                  {kind === "notification" && (
                    <div
                      id="source-speech-panel"
                      role="tabpanel"
                      aria-labelledby="source-speech-tab"
                      data-form-section="speech"
                      hidden={editorSection !== "speech"}
                    >
                      <NotificationOptions
                        value={{
                          summary_enabled: summary,
                          sender_only: senderOnly,
                          debounce_enabled: debounce,
                          debounce_seconds: debounceSeconds,
                        }}
                        onChange={(value) => {
                          setSummary(value.summary_enabled)
                          setSenderOnly(value.sender_only)
                          setDebounce(value.debounce_enabled)
                          setDebounceSeconds(value.debounce_seconds)
                        }}
                        aiConfigured={snapshot.secret_status.summary}
                      />
                    </div>
                  )}

                  <div
                    className="flex flex-col gap-5"
                    id="source-basic-panel"
                    role="tabpanel"
                    aria-labelledby="source-basic-tab"
                    data-form-section="basic"
                    hidden={editorSection !== "basic"}
                  >
                    {kind === "webhook" && (
                      <TextField
                        label={t("来源名称")}
                        placeholder={t("例如：ORIS Agent")}
                        value={name}
                        onChange={(event) => setName(event.target.value)}
                        required
                        maxLength={80}
                      />
                    )}
                    {kind === "mail" && (
                      <>
                        <TextField
                          label={t("邮箱账号")}
                          value={username}
                          onChange={(event) => setUsername(event.target.value)}
                          required
                          autoComplete="username"
                          placeholder="you@example.com"
                          spellCheck={false}
                        />
                      </>
                    )}
                    {kind === "notification" && (
                      <AppPicker
                        value={bundleId}
                        values={source ? undefined : selectedApps}
                        onSelect={(app) => {
                          if (source) {
                            setBundleId(app.bundle_id)
                            setName(app.name)
                          } else
                            setSelectedApps((current) =>
                              current.includes(app.bundle_id)
                                ? current.filter((id) => id !== app.bundle_id)
                                : [...current, app.bundle_id]
                            )
                        }}
                        selectedApp={
                          source ? { bundle_id: bundleId, name } : undefined
                        }
                        excluded={snapshot.sources
                          .filter(
                            (item) =>
                              item.kind === "notification" &&
                              item.id !== source?.id
                          )
                          .map((item) => String(item.config.bundle_id || ""))}
                      />
                    )}
                    {kind === "mail" && (
                      <>
                        {" "}
                        <TextField
                          label={t("来源名称")}
                          value={name}
                          onChange={(event) => setName(event.target.value)}
                          placeholder={
                            username.trim().slice(0, 80) ||
                            t("默认使用邮箱账号")
                          }
                          description={t(
                            "留空使用邮箱账号，也可以填写便于识别的名称。"
                          )}
                          maxLength={80}
                        />
                      </>
                    )}
                    {kind !== "notification" && (
                      <>
                        {" "}
                        {kind === "webhook" && (
                          <div className="mt-4 flex flex-col gap-3">
                            <Preference
                              label={t("合并短时间内的消息")}
                              description={t(
                                "同一来源的连续消息合成一条；持续有消息时也会定期汇总。"
                              )}
                              checked={debounce}
                              onChange={setDebounce}
                            />
                            {debounce && (
                              <NumberField
                                label={t("等待后续消息（秒）")}
                                value={debounceSeconds}
                                onValueChange={setDebounceSeconds}
                                min={1}
                                max={60}
                                required
                                description={t(
                                  "每次收到新消息后重新等待。关闭合并时，已暂存的消息仍会整理入队。"
                                )}
                              />
                            )}
                          </div>
                        )}
                        <div className="mt-4">
                          <Preference
                            label={t("启用这个来源")}
                            description={t("关闭后不再接收此来源的新消息。")}
                            checked={enabled}
                            onChange={setEnabled}
                          />
                          <Preference
                            label={t("使用 AI 整理消息")}
                            description={
                              kind === "mail"
                                ? t(
                                    "开启后将普通邮件整理成短摘要再播报；关闭时保留消息，不自动朗读正文。营销分类和验证码识别仍使用 AI。"
                                  )
                                : debounce
                                  ? t(
                                      "把合并消息整理成短摘要；失败时保留原文并等待重试，不自动朗读正文。"
                                    )
                                  : t(
                                      "把此来源的消息整理成短摘要；关闭时只保留消息。直接说话请求保持原话。"
                                    )
                            }
                            checked={summary}
                            onChange={setSummary}
                          />
                        </div>
                        {summary && !snapshot.secret_status.summary && (
                          <p className="form-hint mt-3">
                            {t(
                              "摘要 AI 尚未配置。消息会保存，等待配置完成后重试摘要。"
                            )}
                          </p>
                        )}
                      </>
                    )}
                  </div>
                  {kind === "mail" && (
                    <div
                      className="flex flex-col gap-5"
                      id="source-connection-panel"
                      role="tabpanel"
                      aria-labelledby="source-connection-tab"
                      data-form-section="connection"
                      hidden={editorSection !== "connection"}
                    >
                      <MailConnectionFields
                        source={source}
                        hasFileStore={Boolean(snapshot.configuration)}
                        authMode={authMode}
                        onAuthModeChange={setAuthMode}
                        credentialMode={credentialMode}
                        onCredentialModeChange={setCredentialMode}
                        password={password}
                        onPasswordChange={setPassword}
                        secretEnv={secretEnv}
                        onSecretEnvChange={setSecretEnv}
                        host={host}
                        onHostChange={setHost}
                        port={port}
                        onPortChange={setPort}
                      />
                    </div>
                  )}
                  <div
                    id="source-advanced-panel"
                    role="tabpanel"
                    aria-labelledby="source-advanced-tab"
                    data-form-section="advanced"
                    hidden={editorSection !== "advanced"}
                  >
                    <SourceFilterFields
                      kind={kind}
                      debounce={debounce}
                      mailbox={mailbox}
                      onMailboxChange={setMailbox}
                      includeKeywords={includeKeywords}
                      onIncludeKeywordsChange={setIncludeKeywords}
                      excludeKeywords={excludeKeywords}
                      onExcludeKeywordsChange={setExcludeKeywords}
                      vipSenders={vipSenders}
                      onVipSendersChange={setVipSenders}
                      mutedSenders={mutedSenders}
                      onMutedSendersChange={setMutedSenders}
                      urgentKeywords={urgentKeywords}
                      onUrgentKeywordsChange={setUrgentKeywords}
                      vipBypassQuiet={vipBypassQuiet}
                      onVipBypassQuietChange={setVipBypassQuiet}
                    />
                  </div>
                </FieldGroup>
              </Tabs>
            </fieldset>
          </div>

          {kind === "mail" && mailBusy && (
            <p className="form-hint pt-3" role="status">
              {t("正在只读验证，尚未切换接收配置…")}
            </p>
          )}
          {kind === "mail" && mailResult && (
            <p
              className="mail-setup-result form-hint px-1 pt-3"
              data-error={!mailResult.success}
              role={mailResult.success ? "status" : "alert"}
            >
              {systemText(mailResult.message)}
            </p>
          )}
          <DialogFooter className="mt-6">
            <Button
              type="button"
              variant="outline"
              onClick={close}
              disabled={pending.has("source-save") || mailBusy}
            >
              {t("取消")}
            </Button>
            {kind === "mail" && (
              <BusyButton
                type="button"
                variant="outline"
                busy={mailBusy}
                onClick={(event) => {
                  const form = event.currentTarget.form
                  if (form?.reportValidity()) void mailAction(false)
                }}
              >
                {t("测试连接")}
              </BusyButton>
            )}
            <BusyButton
              type="submit"
              disabled={
                kind === "notification" &&
                (source ? !bundleId.trim() : selectedApps.length === 0)
              }
              busy={pending.has("source-save") || mailBusy}
            >
              {kind === "mail" ? t("保存并测试") : t("保存来源")}
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}
