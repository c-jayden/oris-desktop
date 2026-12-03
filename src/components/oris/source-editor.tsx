import { NotificationOptions } from "@/components/oris/notification-options"
import { systemText, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Create and edit message sources: notifications, email, and external requests.
import { AppPicker } from "@/components/oris/app-picker"
import {
  BusyButton,
  ChoiceField,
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
                      <ChoiceField
                        label={t("授权码保存方式")}
                        value={credentialMode}
                        onChange={setCredentialMode}
                        options={[
                          {
                            value: "keychain",
                            label: snapshot.configuration
                              ? t("在应用内填写（推荐）")
                              : t("系统钥匙串（推荐）"),
                          },
                          {
                            value: "env",
                            label: t("引用已有环境变量（高级）"),
                          },
                        ]}
                      />{" "}
                      {credentialMode === "keychain" ? (
                        <TextField
                          label={t("授权码或应用密码")}
                          value={password}
                          disabled={
                            source?.config.credential_origin === "process_env"
                          }
                          onChange={(event) => setPassword(event.target.value)}
                          type="password"
                          autoComplete="new-password"
                          placeholder={
                            source?.config.password_configured
                              ? t("已配置，留空保留")
                              : t("填写邮箱专用授权码")
                          }
                          description={
                            source?.config.credential_origin === "process_env"
                              ? t("由外部配置管理，请修改配置后重启。")
                              : snapshot.configuration
                                ? t(
                                    "测试通过后才更新连接；留空保留现有授权码。"
                                  )
                                : t("填写邮箱提供的专用授权码。")
                          }
                        />
                      ) : (
                        <TextField
                          label={t(".env 授权码变量")}
                          value={secretEnv}
                          onChange={(event) => setSecretEnv(event.target.value)}
                          required
                          pattern="ORIS_[A-Za-z0-9_]+"
                          spellCheck={false}
                          description={t(
                            "例如 ORIS_WORK_MAIL_PASSWORD；可在本页切换保存方式。"
                          )}
                        />
                      )}
                      <TextField
                        label={t("IMAP 服务器")}
                        placeholder="imap.example.com"
                        value={host}
                        onChange={(event) => setHost(event.target.value)}
                        required
                        spellCheck={false}
                        description={t(
                          "填写邮箱服务商提供的 IMAP 地址，默认使用 TLS 端口 993。"
                        )}
                      />
                      <NumberField
                        label={t("TLS 端口")}
                        value={port}
                        onValueChange={setPort}
                        min={1}
                        max={65535}
                        required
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
                    <FieldGroup>
                      {kind === "mail" && (
                        <>
                          <TextField
                            label={t("接收文件夹")}
                            value={mailbox}
                            onChange={(event) => setMailbox(event.target.value)}
                            required
                          />
                        </>
                      )}
                      <div className="form-columns">
                        <TextField
                          label={t("只接收包含这些词的消息")}
                          value={includeKeywords}
                          onChange={(event) =>
                            setIncludeKeywords(event.target.value)
                          }
                          placeholder={t("留空接收全部")}
                          description={t("逗号分隔，命中任意一个即可")}
                        />
                        <TextField
                          label={t("忽略包含这些词的消息")}
                          value={excludeKeywords}
                          onChange={(event) =>
                            setExcludeKeywords(event.target.value)
                          }
                          placeholder={t("例如：促销，验证码")}
                          description={t("忽略规则优先；原文保留为过滤记录")}
                        />
                      </div>
                      <div className="form-columns">
                        <TextField
                          label={t("VIP 发送方（优先播报）")}
                          value={vipSenders}
                          onChange={(event) =>
                            setVipSenders(event.target.value)
                          }
                          placeholder={t("例如：boss@corp.com，张三")}
                          description={t(
                            "命中发件人或标题时提升为紧急并跳过合并等待。"
                          )}
                        />
                        <TextField
                          label={t("静音发送方（静默过滤）")}
                          value={mutedSenders}
                          onChange={(event) =>
                            setMutedSenders(event.target.value)
                          }
                          placeholder={t("例如：noreply@，广告群")}
                          description={t(
                            "本地直接静默过滤，不消耗 AI 摘要与语音额度。"
                          )}
                        />
                      </div>
                      <TextField
                        label={t("紧急关键词（选填）")}
                        value={urgentKeywords}
                        onChange={(event) =>
                          setUrgentKeywords(event.target.value)
                        }
                        placeholder={t("例如：部署失败，服务中断")}
                        description={
                          debounce
                            ? t(
                                "命中后优先播报合并结果；仍遵守过滤和播报规则。"
                              )
                            : t(
                                "逗号分隔，命中后立即入队，不打断当前播放；仍遵守过滤、在场与勿扰规则。"
                              )
                        }
                      />
                      <Preference
                        label={t("VIP 与紧急消息允许穿透定时勿扰")}
                        description={t(
                          "仅穿透定时勿扰时段；锁屏、离座、手动静音或系统静音时仍不会播报。"
                        )}
                        checked={vipBypassQuiet}
                        onChange={setVipBypassQuiet}
                      />
                    </FieldGroup>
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
