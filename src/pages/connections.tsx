// Create and edit message sources: notifications, email, and external requests.
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react"
import {
  Bell,
  CircleAlert,
  Copy,
  KeyRound,
  Mail,
  MessageSquareText,
  Plus,
  Radio,
  Settings2,
  Trash2,
  Webhook,
} from "lucide-react"
import { api, type Source, type SourceKind } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { mailDraftId as createMailDraftId } from "@/lib/mail-draft-id"
import { errorText } from "@/lib/presentation"
import { sourceReady } from "@/lib/onboarding"
import { revealInvalidField } from "@/lib/editor-tabs"
import { Sheet, SheetTrigger, SheetContent, SheetHeader, SheetTitle, SheetDescription } from "@/components/ui/sheet"
import { notificationAccessMessage } from "@/lib/notification-access"
import { SmsSettings } from "@/components/oris/sms-settings"
import { MailReview, type ReviewDraft } from "@/components/oris/mail-review"
import { AppPicker } from "@/components/oris/app-picker"
import { Button } from "@/components/ui/button"
import { Badge } from "@/components/ui/badge"
import { Tabs, TabsList, TabsTrigger, TabsContent } from "@/components/ui/tabs"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { FieldGroup } from "@/components/ui/field"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Switch } from "@/components/ui/switch"
import {
  BusyButton,
  ChoiceField,
  Preference,
  TextField,
  NumberField,
} from "@/components/oris/form-controls"

const kindLabels: Record<SourceKind, string> = {
  webhook: "外部请求",
  mail: "邮箱",
  notification: "系统通知",
  sms: "短信",
}
const kindIcons = { webhook: Webhook, mail: Mail, notification: Bell, sms: MessageSquareText }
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
function SourceEditor({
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
  const { snapshot, perform, pending } = useWorkspace()
  const origin = useRef<HTMLElement | null>(document.activeElement instanceof HTMLElement ? document.activeElement : null)
  const tokenAfterClose = useRef<string | null>(null)
  const [closing, setClosing] = useState(false)
  const close = () => setClosing(true)
  const [editorSection, setEditorSection] = useState("basic")
  const [invalid, setInvalid] = useState(false)
  const [mailDraftId] = useState(() => source?.id || createMailDraftId())
  const [mailBusy, setMailBusy] = useState(false)
  const [mailResult, setMailResult] = useState<{success:boolean;message:string} | null>(null)
  const draftSource = useRef(source)
  const draftToken = useRef<string | null>(null)
  const [name, setName] = useState(source?.name || "")
  const [enabled, setEnabled] = useState(source?.enabled ?? true)
  const [summary, setSummary] = useState(source?.summary_enabled ?? false)
  const [debounce,setDebounce]=useState(source?.config.debounce_enabled===true)
  const [debounceSeconds,setDebounceSeconds]=useState(Number(source?.config.debounce_seconds??5))
  const [host, setHost] = useState(configString(source, "host"))
  const [port, setPort] = useState(Number(source?.config.port || 993))
  const [username, setUsername] = useState(configString(source, "username"))
  const [mailbox, setMailbox] = useState(
    configString(source, "mailbox", "INBOX")
  )
  const [secretEnv, setSecretEnv] = useState(configString(source, "secret_env"))
  const [password, setPassword] = useState("")
  const [credentialMode, setCredentialMode] = useState(
    source?.config.credential_mode === "managed" ? "keychain" : secretEnv ? "env" : "keychain"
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
  const [bundleId, setBundleId] = useState(configString(source, "bundle_id"))
  const [selectedApps, setSelectedApps] = useState<string[]>([])
  const mailAction = async (save: boolean) => {
    if (mailBusy) return
    if (!username.trim()) { setEditorSection("basic"); setInvalid(true); return }
    if (!host.trim()) { setEditorSection("connection"); setInvalid(true); return }
    if (!mailbox.trim()) { setEditorSection("advanced"); setInvalid(true); return }
    const words = (text: string) => text.split(/[,，\n]/).map((s) => s.trim()).filter(Boolean)
    const draft: Source = { id: mailDraftId, name: name.trim() || username.trim().slice(0,80), kind: "mail", enabled, sensitivity: "normal", summary_enabled: summary, token_hint: null, created_at: source?.created_at ?? Date.now(), config: {id:mailDraftId, host:host.trim(), port, username:username.trim(), mailbox:mailbox.trim(), credential_mode:credentialMode === "env" ? "reference" : "managed", secret_env:credentialMode === "env" ? secretEnv.trim() : "", include_keywords:words(includeKeywords),exclude_keywords:words(excludeKeywords),urgent_keywords:words(urgentKeywords)} }
    setMailBusy(true);setMailResult(null)
    try {
      const result = await api.mailSetup(draft, credentialMode === "env" ? "" : password, save)
      setMailResult({success:result.success,message: !save && result.success ? "草稿只读测试成功，尚未保存或切换采集配置。" : result.message})
      if (result.activated) { setPassword(""); await perform("source-save", async () => {}, "邮箱配置已保存并通过只读验证"); close() }
    } catch(error) {setMailResult({success:false,message:`操作未完成，当前连接未切换。${errorText(error)}`})}
    finally {setMailBusy(false)}
  }
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (kind === "mail") { await mailAction(true); return }
    if (kind === "notification") {
      const ids = source ? [bundleId].filter(Boolean) : selectedApps
      if (!ids.length) return
      const ok = await perform("source-save", () => api.saveNotificationApps(ids, source?.id ?? null), source ? "通知应用已更新" : "通知应用已添加")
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
          debounce_enabled:debounce,
          debounce_seconds:debounceSeconds,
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
      "消息来源已保存"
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
      <DialogContent className="sm:max-w-xl mail-source-dialog" onCloseAutoFocus={event => { event.preventDefault(); origin.current?.focus(); onClose(); if (tokenAfterClose.current) onToken(tokenAfterClose.current) }}>
        <DialogHeader>
          <DialogTitle>
            {source ? "编辑" : "添加"}
            {kindLabels[kind]}
          </DialogTitle>
          <DialogDescription>
            {kind === "mail"
              ? "仅接收连接之后的新邮件，不标记已读，不发送邮件。"
              : kind === "notification"
                ? "只接收指定应用的通知，能否读取取决于系统版本与权限。"
                : "为外部请求来源创建独立入口和访问令牌。"}
          </DialogDescription>
        </DialogHeader>
        <form
          onChangeCapture={() => { if (!mailBusy) setMailResult(null) }}
          onInvalidCapture={(event) => { setInvalid(true); revealInvalidField(event, setEditorSection) }}
          onSubmit={(event) => {
            void submit(event)
          }}
        >
          <div className="dialog-form">
            <fieldset disabled={mailBusy} className="m-0 min-w-0 border-0 p-0">
            <Tabs className="editor-tabs" value={editorSection} onValueChange={setEditorSection}>
              {kind !== "notification" && <TabsList variant="line" aria-label="来源设置">
                <TabsTrigger value="basic" id="source-basic-tab" aria-controls="source-basic-panel">基本设置</TabsTrigger>
                {kind === "mail" && <TabsTrigger value="connection" id="source-connection-tab" aria-controls="source-connection-panel">连接</TabsTrigger>}
                <TabsTrigger value="advanced" id="source-advanced-tab" aria-controls="source-advanced-panel">{kind === "mail" ? "收取与筛选" : "消息筛选"}</TabsTrigger>
              </TabsList>}
              {invalid && <p className="form-hint" role="alert">请检查当前页中未填写或超出范围的项目。</p>}
            <FieldGroup>
              <div className="flex flex-col gap-5" id="source-basic-panel" role={kind === "notification" ? undefined : "tabpanel"} aria-labelledby={kind === "notification" ? undefined : "source-basic-tab"} data-form-section="basic" hidden={editorSection !== "basic"}>
              {kind === "webhook" && (
                <TextField
                  label="来源名称"
                  placeholder="例如：ORIS Agent"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  required
                  maxLength={80}
                />
              )}
              {kind === "mail" && (
                <>
                  <TextField
                    label="邮箱账号"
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
                    if (source) { setBundleId(app.bundle_id); setName(app.name) }
                    else setSelectedApps((current) => current.includes(app.bundle_id) ? current.filter((id) => id !== app.bundle_id) : [...current, app.bundle_id])
                  }}
                  selectedApp={source ? { bundle_id: bundleId, name } : undefined}
                  excluded={snapshot.sources.filter((item) => item.kind === "notification" && item.id !== source?.id).map((item) => String(item.config.bundle_id || ""))}
                />
              )}
              {kind === "mail" && <>                      <TextField
                        label="来源名称"
                        value={name}
                        onChange={(event) => setName(event.target.value)}
                        placeholder={username.trim().slice(0, 80) || "默认使用邮箱账号"}
                        description="留空使用邮箱账号，也可以填写便于识别的名称。"
                        maxLength={80}
                      />
</>}
              {kind !== "notification" && <>                {kind==="webhook" && <div className="mt-4 flex flex-col gap-3"><Preference label="合并短时间内的消息" description="同一来源的连续消息合成一条；持续有消息时也会定期汇总。" checked={debounce} onChange={setDebounce}/>{debounce&&<NumberField label="等待后续消息（秒）" value={debounceSeconds} onValueChange={setDebounceSeconds} min={1} max={60} required description="每次收到新消息后重新等待。关闭合并时，已暂存的消息仍会整理入队。"/>}</div>}
                <div className="mt-4">
                  <Preference
                    label="启用这个来源"
                    description="关闭后不再接收此来源的新消息。"
                    checked={enabled}
                    onChange={setEnabled}
                  />
                  <Preference
                    label="使用 AI 整理消息"
                    description={kind === "mail" ? "控制普通邮件是否整理成播报摘要。新邮件的营销分类和验证码识别仍使用已配置的 AI 服务。" : debounce?"把合并消息交给摘要服务；失败时按合并原文入队并标明原因。":"把此来源的原文发送给配置的摘要服务；直接说话请求不会改写。"}
                    checked={summary}
                    onChange={setSummary}
                  />
                </div>
                {summary && !snapshot.secret_status.summary && (
                  <p className="form-hint mt-3">
                    摘要 AI 尚未配置。消息会保存，等待配置完成后重试摘要。
                  </p>
                )}</>}
              </div>
              {kind === "mail" && <div className="flex flex-col gap-5" id="source-connection-panel" role="tabpanel" aria-labelledby="source-connection-tab" data-form-section="connection" hidden={editorSection !== "connection"}>
                      <ChoiceField
                        label="授权码保存方式"
                        value={credentialMode}
                        onChange={setCredentialMode}
                        options={[
                          { value: "keychain", label: snapshot.configuration ? "在应用内填写（推荐）" : "系统钥匙串（推荐）" },
                          { value: "env", label: "引用已有环境变量（高级）" },
                        ]}
                      />                  {credentialMode === "keychain" ? (
                    <TextField
                      label="授权码或应用密码"
                      value={password}
                      disabled={source?.config.credential_origin === "process_env"}
                      onChange={(event) => setPassword(event.target.value)}
                      type="password"
                      autoComplete="new-password"
                      placeholder={source?.config.password_configured ? "已配置，留空保留" : "填写邮箱专用授权码"}
                      description={source?.config.credential_origin === "process_env" ? "由启动环境提供；请修改对应环境变量后重启，界面不能覆盖。" : snapshot.configuration ? "仅测试不保存；保存并测试会暂存到 .env，验证通过才切换连接。留空复用现有凭据。" : "使用邮箱提供的专用授权码，保存到系统钥匙串。"}
                    />
                  ) : (
                    <TextField
                      label=".env 授权码变量"
                      value={secretEnv}
                      onChange={(event) => setSecretEnv(event.target.value)}
                      required
                      pattern="ORIS_[A-Za-z0-9_]+"
                      spellCheck={false}
                      description="例如 ORIS_WORK_MAIL_PASSWORD；可在本页切换保存方式。"
                    />
                  )}
                  <TextField
                    label="IMAP 服务器"
                    placeholder="imap.example.com"
                    value={host}
                    onChange={(event) => setHost(event.target.value)}
                    required
                    spellCheck={false}
                    description="填写邮箱服务商提供的 IMAP 地址，默认使用 TLS 端口 993。"
                  />
                <NumberField label="TLS 端口" value={port} onValueChange={setPort} min={1} max={65535} required />
              </div>}
              {kind !== "notification" && <div id="source-advanced-panel" role="tabpanel" aria-labelledby="source-advanced-tab" data-form-section="advanced" hidden={editorSection !== "advanced"}>
                <FieldGroup>
                  {kind === "mail" && (
                    <>
                      <TextField label="接收文件夹" value={mailbox} onChange={(event) => setMailbox(event.target.value)} required />

                    </>
                  )}
                  <div className="form-columns">
                    <TextField
                      label="只接收包含这些词的消息"
                      value={includeKeywords}
                      onChange={(event) =>
                        setIncludeKeywords(event.target.value)
                      }
                      placeholder="留空接收全部"
                      description="逗号分隔，命中任意一个即可"
                    />
                    <TextField
                      label="忽略包含这些词的消息"
                      value={excludeKeywords}
                      onChange={(event) =>
                        setExcludeKeywords(event.target.value)
                      }
                      placeholder="例如：促销，验证码"
                      description="忽略规则优先；原文保留为过滤记录"
                    />
                  </div>
                  <TextField
                    label="紧急关键词（选填）"
                    value={urgentKeywords}
                    onChange={(event) => setUrgentKeywords(event.target.value)}
                    placeholder="例如：部署失败，服务中断"
                    description={debounce?"命中后优先播报合并结果；仍遵守过滤和播报规则。":"逗号分隔，命中后立即入队，不打断当前播放；仍遵守过滤、在场与勿扰规则。"}
                  />
                </FieldGroup>

              </div>}
            </FieldGroup>
            </Tabs>
            </fieldset>
          </div>

          {kind === "mail" && mailBusy && <p className="form-hint pt-3" role="status">正在只读验证，尚未切换接收配置…</p>}
          {kind === "mail" && mailResult && <p className="mail-setup-result form-hint px-1 pt-3" data-error={!mailResult.success} role={mailResult.success ? "status" : "alert"}>{mailResult.message}</p>}
          <DialogFooter className="mt-6">
            <Button
              type="button"
              variant="outline"
              onClick={close}
              disabled={pending.has("source-save") || mailBusy}
            >
              取消
            </Button>
            {kind === "mail" && <BusyButton type="button" variant="outline" busy={mailBusy} onClick={(event) => { const form=event.currentTarget.form; if (form?.reportValidity()) void mailAction(false) }}>测试连接</BusyButton>}
            <BusyButton
              type="submit"
              disabled={
                kind === "notification" && (source ? !bundleId.trim() : selectedApps.length === 0)
              }
              busy={pending.has("source-save") || mailBusy}
            >
              {kind === "mail" ? "保存并测试" : "保存来源"}
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function ConnectionsPage({
  onConnectionSettings, onConfigureSms,
  reviewResume, onConfigureReview, onReviewDraftChange, onViewReviewSummary,
  initialSection = "",
  onBlockingChange,
}: {
  onViewReviewSummary?: (id:string)=>void
  reviewResume?: ReviewDraft | null
  onConfigureReview?: (draft:ReviewDraft)=>void
  onReviewDraftChange?: (draft:ReviewDraft)=>void
  onConfigureSms?: () => void
  onConnectionSettings?: () => void
  initialSection?: string
  onBlockingChange?: (blocked: boolean) => void
}) {
  const { snapshot, perform, pending, confirm, saveSettings } = useWorkspace()
  const [tab, setTab] = useState<SourceKind>(() => {
    const isSourceTab = (value: string | null): value is SourceKind =>
      value !== null && ["notification", "mail", "webhook", "sms"].includes(value)
    if (initialSection === "mail-review") return "mail"
    if (isSourceTab(initialSection)) return initialSection
    try {
      const remembered = localStorage.getItem("oris-connections-tab")
      if (isSourceTab(remembered)) return remembered
    } catch { /* Storage can be unavailable; navigation still works. */ }
    return "notification"
  })
  useEffect(() => {
    try { localStorage.setItem("oris-connections-tab", tab) } catch { /* Optional UI preference. */ }
  }, [tab])
  const [editor, setEditor] = useState<{
    source: Source | null
    kind: SourceKind
  } | null>(null)
  const [token, setToken] = useState<string | null>(null)
  const [helpOpen, setHelpOpen] = useState(false)
  const [historyOpen,setHistoryOpen] = useState(false)
  const [reviewLaunchPending,setReviewLaunchPending]=useState(initialSection==="mail-review")
  const onReviewOpenChange=useCallback((value:boolean)=>{setHistoryOpen(value);if(value)setReviewLaunchPending(false)},[])
  const [exampleCopy, setExampleCopy] = useState("")
  const [selectedInterface, setSelectedInterface] = useState("")
  const addresses=snapshot.diagnostics.api_addresses ?? []
  const address=addresses.find((a)=>`${a.interface}:${a.address}`===selectedInterface) ?? addresses[0]
  const bound=snapshot.diagnostics.api_bound
  const serverHost =
    snapshot.settings.server.host === "0.0.0.0"
      ? "127.0.0.1"
      : snapshot.settings.server.host
  const baseUrl = `http://${serverHost}:${snapshot.diagnostics.api_bound?.port ?? snapshot.settings.server.port}`
  const sources = snapshot.sources.filter((source) => source.kind === tab)
  const Icon = kindIcons[tab]
  const access = snapshot.diagnostics.notification_access
  const macNotification = snapshot.capabilities?.platform !== "windows"
  const notificationDetail = notificationAccessMessage(access)
  const copy = (text: string) => {
    void perform("copy", () => navigator.clipboard.writeText(text), "已复制")
  }
  useEffect(() => {
    onBlockingChange?.(Boolean(editor || token || helpOpen || historyOpen))
  }, [editor, token, helpOpen, historyOpen, onBlockingChange])
  useEffect(() => () => onBlockingChange?.(false), [onBlockingChange])
  const sourceRows = sources.length ? (
    sources.map((source) => {
      const status =
        source.kind === "mail"
          ? !source.enabled ? "已停用" : snapshot.diagnostics.mail[source.id] ||
            (source.config.password_configured
              ? "已配置，等待同步"
              : "等待填写邮箱授权码")
          : source.kind === "notification"
            ? String(source.config.bundle_id || "未配置应用")
            : source.config.last_received_at
              ? `最近接收：${new Date(Number(source.config.last_received_at)).toLocaleString()}`
              : "尚未收到请求"
      return (
        <div className="source-row" key={source.id}>
          <div className="source-row-icon">
            <Icon />
          </div>
          <div className="source-row-copy">
            <div className="flex items-center gap-2">
              <strong>{source.name}</strong>
              {sourceReady(snapshot, source) && (
                <Badge variant="success">已就绪</Badge>
              )}
              {source.summary_enabled && (
                <Badge variant="secondary">AI 摘要</Badge>
              )}
            </div>
            <p>
              {source.config.credential_unavailable
                ? (snapshot.configuration ? "旧授权码待迁移，也可以在编辑中重新填写" : "系统凭据库暂不可读，无需重新填写授权码")
                : status}
            </p>
            {source.kind === "mail" &&
              source.config.credential_unavailable === true && (
                <BusyButton
                  size="sm"
                  variant="outline"
                  busy={pending.has(`secret:${source.id}`)}
                  onClick={() =>
                    void perform(
                      `secret:${source.id}`,
                      () => api.authorizeSecret(`mail:${source.id}`),
                      snapshot.configuration ? "旧授权码已迁移" : "系统凭据库访问已恢复"
                    )
                  }
                >
                  {snapshot.configuration ? "迁移旧授权码" : "恢复授权码访问"}
                </BusyButton>
              )}
            {source.kind === "mail" &&
              source.enabled &&
              !snapshot.onboarding?.mail_tested[source.id] && (
                <p>请在编辑邮箱中验证连接并保存配置。</p>
              )}
          </div>
          <div className="source-row-actions">
            {source.kind === "webhook" && (
              <Button
                variant="ghost"
                size="icon"
                aria-label={`重新生成 ${source.name} 的令牌`}
                onClick={() =>
                  confirm({
                    title: "重新生成访问令牌？",
                    description: "旧令牌会立即失效，需要在调用方更新新令牌。",
                    label: "重新生成",
                    onConfirm: async () => {
                      const result = await api.rotateToken(source.id)
                      setToken(result.token)
                    },
                  })
                }
              >
                <KeyRound />
              </Button>
            )}
            <Button
              variant="ghost"
              size="icon"
              aria-label={`编辑 ${source.name}`}
              onClick={() => setEditor({ source, kind: tab })}
            >
              <Settings2 />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label={`删除 ${source.name}`}
              onClick={() =>
                confirm({
                  title: `删除“${source.name}”？`,
                  description:
                    "将停止接收这个来源的消息，并撤销它的访问令牌。已有记录按保留期限清理。",
                  label: "删除来源",
                  destructive: true,
                  onConfirm: () => api.deleteSource(source.id),
                })
              }
            >
              <Trash2 />
            </Button>
            <Switch
              aria-label={`启用 ${source.name}`}
              checked={source.enabled}
              disabled={pending.has(`source:${source.id}`)}
              onCheckedChange={(enabled) => {
                void perform(`source:${source.id}`, () =>
                  api.saveSource({ ...source, enabled })
                )
              }}
            />
          </div>
        </div>
      )
    })
  ) : (
    <Empty className="my-5 min-h-48">
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <Icon />
        </EmptyMedia>
        <EmptyTitle>
          还没有
          {tab === "webhook"
            ? "外部请求来源"
            : tab === "mail"
              ? "连接的邮箱"
              : "选定的通知应用"}
        </EmptyTitle>
        <EmptyDescription>
          {tab === "webhook"
            ? "接收脚本、应用和 AI 发来的消息。"
            : tab === "mail"
              ? "支持使用 IMAP 与授权码的邮箱，只接收新的邮件。"
              : "选择需要提醒的应用，让 ORIS 在合适的时候说给你听。"}
        </EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
  return (
    <div className="content-page">
      <Tabs value={tab} onValueChange={(value) => setTab(value as SourceKind)}>
        <div className="source-toolbar">
          <TabsList aria-label="消息来源类型">
            <TabsTrigger value="notification">系统通知</TabsTrigger>
            <TabsTrigger value="mail">邮箱</TabsTrigger>
            <TabsTrigger value="sms">短信</TabsTrigger>
            <TabsTrigger value="webhook">外部请求</TabsTrigger>
          </TabsList>
          <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">
          {tab === "mail" && <MailReview sources={snapshot.sources.filter(source=>source.kind==="mail")} onOpenChange={onReviewOpenChange} resume={reviewResume} onConfigure={onConfigureReview} onDraftChange={onReviewDraftChange} openOnMount={reviewLaunchPending} onViewSummary={onViewReviewSummary} />}

          {tab === "webhook" && <Sheet open={helpOpen} onOpenChange={(open) => { setHelpOpen(open); setExampleCopy("") }}>
            <SheetTrigger asChild><Button variant="ghost" size="sm">接入方式与调用示例</Button></SheetTrigger>
            <SheetContent className="info-sheet">
              <SheetHeader className="pr-12"><SheetTitle>接入方式与调用示例</SheetTitle><SheetDescription>使用对应来源的访问令牌接入；示例使用本机地址，不包含已保存的秘密。{!snapshot.diagnostics.api_running && " 接口尚未监听，当前仅显示配置示例。"}</SheetDescription></SheetHeader>
              <div className="info-sheet-body">              <div className="endpoint-list">
                <div className="endpoint-row">
                  <code>POST /v1/speak</code>
                  <span>原文进入播报队列</span>
                </div>
                <div className="endpoint-row">
                  <code>POST /v1/events</code>
                  <span>接收消息，按来源规则整理</span>
                </div>
                <div className="endpoint-row">
                  <code>GET /v1/jobs/&#123;id&#125;</code>
                  <span>查询播放状态与等待原因</span>
                </div>
                <div className="endpoint-row">
                  <code>POST /v1/jobs/&#123;id&#125;/cancel</code>
                  <span>取消此来源自己的任务</span>
                </div>
              </div>
              <div className="mb-3 flex items-center justify-between">
                <h3 className="section-heading mb-0">直接说话</h3>
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() =>
                    void navigator.clipboard.writeText(
                      `curl '${baseUrl}/v1/speak' -H 'Authorization: Bearer <TOKEN>' -H 'Content-Type: application/json' -d '{"text":"部署已完成，有一个结果需要你确认。","event_id":"deploy-001"}'`
                    ).then(() => setExampleCopy("已复制")).catch(() => setExampleCopy("复制失败，请选择代码手动复制。"))
                  }
                >
                  <Copy data-icon="inline-start" />
                  复制示例
                </Button>
              </div>
              {exampleCopy && <p className="form-hint mb-2" role="status">{exampleCopy}</p>}
              <pre className="code-block">{`POST ${baseUrl}/v1/speak\nAuthorization: Bearer <TOKEN>\nContent-Type: application/json\n\n{\n  "text": "部署已完成，有一个结果需要你确认。",\n  "event_id": "deploy-001"\n}`}</pre>
              <p className="form-hint mt-3">
                返回 202 和 job_id 代表已保存并入队。相同来源重复使用 event_id
                不会重复播报；播放仍遵守在场与勿扰规则。
              </p>
</div>
            </SheetContent>
          </Sheet>}
          {tab !== "sms" && <Button
            variant="outline"
            size="sm"
            onClick={() => setEditor({ source: null, kind: tab })}
          >
            <Plus data-icon="inline-start" />
            添加
          </Button>}
          </div>
        </div>
        <TabsContent value={tab}>

          <p className="source-description">
            {tab === "webhook"
              ? "接收脚本、应用和 AI 发来的消息。"
              : tab === "sms"
                ? "接收新的服务短信和验证码，不导入聊天历史。"
              : tab === "mail"
                ? "连接邮箱，只接收后续新邮件。"
                : "选择应用，接收它们发出的系统通知；未发出通知的应用消息不在监听范围内。"}
          </p>
          {tab === "webhook" && (
            <Alert>
              <AlertTitle className="flex items-center justify-between gap-3">
                <span className="inline-flex items-center gap-2"><Radio className="size-4 shrink-0" />{snapshot.diagnostics.api_running
                  ? "本地接口运行中"
                  : snapshot.settings.server.enabled
                    ? "本地接口未就绪"
                    : "本地接口已关闭"}</span>
                {onConnectionSettings && <Button variant="ghost" size="sm" onClick={onConnectionSettings}>连接设置</Button>}
              </AlertTitle>
              <AlertDescription>
                {snapshot.diagnostics.api_running && bound ? <>
                  <div className="flex flex-wrap items-center gap-2"><span className="font-mono">http://127.0.0.1:{bound.port}</span><Button size="sm" variant="outline" onClick={()=>copy(`http://127.0.0.1:${bound.port}`)}>复制本机地址</Button></div>
                  <span>{bound.host==="0.0.0.0" ? "当前监听：本机与网络接口" : "当前仅允许本机访问"}</span>
                  {bound.host==="0.0.0.0" && (address ? <>
                    <ChoiceField label="网络接口" value={`${address.interface}:${address.address}`} onChange={setSelectedInterface} options={addresses.map((a)=>({value:`${a.interface}:${a.address}`,label:`${a.interface} · ${a.address}`}))} />
                    <div className="flex flex-wrap items-center gap-2"><span className="font-mono">{address.url}</span><Button size="sm" variant="outline" onClick={()=>copy(address.url)}>复制网络地址</Button></div>
                    <span>请选择对方设备可达的接口。同网段、VPN 和防火墙会影响可达性；没有自动修改防火墙或配置公网映射。</span>
                  </> : <span>已开启网络监听，但未找到可用的非回环 IPv4 地址，请检查网络连接。</span>)}
                </> : <span>接口尚未监听，当前没有可用的接入地址。</span>}
                {snapshot.diagnostics.api_error && <span className="mt-1 block">{snapshot.diagnostics.api_error}</span>}
                {bound && (bound.host!==snapshot.settings.server.host || bound.port!==snapshot.settings.server.port) && <span>设置正在切换；上方显示当前实际监听地址。</span>}
              </AlertDescription>
            </Alert>
          )}
          {tab === "notification" && (
            <>
              <Preference
                label="接收系统通知"
                description="仅采集下面启用的应用。系统能力不足时明确标记，不保证覆盖所有通知。"
                checked={snapshot.settings.notifications_enabled}
                onChange={(enabled) => {
                  void saveSettings({ notifications_enabled: enabled })
                }}
                disabled={pending.has("settings")}
              />
              {(access.available !== true || access.database === false) && (
                <Alert className="notification-access-alert mt-4">
                  <CircleAlert />
                  <AlertTitle>{access.available === true ? "通知读取范围有限" : "通知读取尚未可用"}</AlertTitle>
                  <AlertDescription>
                    {macNotification ? notificationDetail : String(
                      access.message ||
                        (snapshot.capabilities?.notification_status === "package_identity_required"
                          ? "Windows 通知监听需要带应用身份的安装包，请安装受支持的 ORIS 版本。API 与邮箱仍可正常接入。"
                          : snapshot.capabilities?.notification_status === "denied"
                            ? "系统尚未允许通知监听，请检查系统通知权限。"
                            : snapshot.capabilities?.platform === "windows"
                              ? "当前 Windows 环境尚未提供通知读取能力，可先通过 API 或邮箱接收消息。"
                              : "请在权限设置中检查通知读取所需权限，具体兼容性将在本机检查后显示。")
                    )}
                  </AlertDescription>
                  {macNotification && (access.database_status === "permission_required" || access.status === "permission_required") && <BusyButton className="notification-permission-action" variant="outline" size="sm" busy={pending.has("notification-settings")} onClick={() => void perform("notification-settings", () => api.presence("open_full_disk_settings"))}>打开系统设置</BusyButton>}
                </Alert>
              )}
              {snapshot.capabilities?.platform === "windows" && (
                <div className="mt-4 flex flex-wrap gap-2">
                  <BusyButton variant="outline" size="sm" busy={pending.has("notifications-permission")} disabled={snapshot.capabilities.notification_status === "package_identity_required"} onClick={() => void perform("notifications-permission", () => api.presence("request_notifications"))}>允许通知监听</BusyButton>
                  <BusyButton variant="ghost" size="sm" busy={pending.has("notifications-settings")} onClick={() => void perform("notifications-settings", () => api.presence("open_notifications_settings"))}>打开系统通知设置</BusyButton>
                </div>
              )}
            </>
          )}
          {tab === "sms" ? <SmsSettings onConfigureAI={onConfigureSms} /> : sourceRows}
          {tab === "mail" && (
            <p className="form-hint mt-5">
              如果同一邮箱也开启了系统通知，可能收到两份提醒。建议只启用一种来源；无法准确关联时，ORIS
              不会按相似文本误删消息。
            </p>
          )}
        </TabsContent>
      </Tabs>
      {editor && (
        <SourceEditor
          key={editor.source?.id || editor.kind}
          source={editor.source}
          kind={editor.kind}
          open
          onClose={() => setEditor(null)}
          onToken={setToken}
        />
      )}
      <Dialog
        open={Boolean(token)}
        onOpenChange={(open) => {
          if (!open) setToken(null)
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>保存这个访问令牌</DialogTitle>
            <DialogDescription>
              令牌只在创建时完整展示。把它配置到调用方后关闭此窗口。
            </DialogDescription>
          </DialogHeader>
          <pre className="code-block break-all whitespace-pre-wrap">
            {token}
          </pre>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => {
                if (token) copy(token)
              }}
            >
              <Copy data-icon="inline-start" />
              复制令牌
            </Button>
            <Button onClick={() => setToken(null)}>已保存</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
