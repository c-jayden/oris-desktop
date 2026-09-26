// Create and edit message sources: notifications, email, and external requests.
import { useEffect, useRef, useState, type FormEvent } from "react"
import {
  Bell,
  CircleAlert,
  Copy,
  KeyRound,
  Mail,
  Plus,
  Radio,
  Settings2,
  Trash2,
  Webhook,
} from "lucide-react"
import { api, type Source, type SourceKind } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { sourceReady } from "@/lib/onboarding"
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
  webhook: "应用与 AI",
  mail: "邮箱",
  notification: "系统通知",
}
const kindIcons = { webhook: Webhook, mail: Mail, notification: Bell }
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
  const draftSource = useRef(source)
  const draftToken = useRef<string | null>(null)
  const [name, setName] = useState(source?.name || "")
  const [enabled, setEnabled] = useState(source?.enabled ?? true)
  const [summary, setSummary] = useState(source?.summary_enabled ?? false)
  const [host, setHost] = useState(configString(source, "host"))
  const [port, setPort] = useState(Number(source?.config.port || 993))
  const [username, setUsername] = useState(configString(source, "username"))
  const [mailbox, setMailbox] = useState(
    configString(source, "mailbox", "INBOX")
  )
  const [secretEnv, setSecretEnv] = useState(configString(source, "secret_env"))
  const [password, setPassword] = useState("")
  const [credentialMode, setCredentialMode] = useState(
    secretEnv ? "env" : "keychain"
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
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    if (kind === "notification" && !bundleId.trim()) return
    const ok = await perform(
      "source-save",
      async () => {
        let saved = draftSource.current
        if (!saved) {
          const created = await api.createSource(name.trim(), kind)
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
        }
        if (kind === "mail")
          Object.assign(config, {
            id: saved.id,
            host: host.trim(),
            port,
            username: username.trim(),
            mailbox: mailbox.trim(),
            secret_env: credentialMode === "env" ? secretEnv.trim() : "",
          })
        if (kind === "notification") config.bundle_id = bundleId.trim()
        if (
          kind === "mail" &&
          credentialMode === "keychain" &&
          password.trim()
        ) {
          // Remove an old environment binding before writing the new Keychain value.
          if (saved.config.secret_env)
            await api.saveSource({ ...saved, config, enabled: false })
          await api.secret(`mail:${saved.id}`, password.trim())
        }
        await api.saveSource({
          ...saved,
          name: name.trim(),
          enabled,
          sensitivity: "normal",
          summary_enabled: summary,
          config,
        })
        if (
          kind === "notification" &&
          enabled &&
          !snapshot.settings.notifications_enabled
        )
          await api.settings({ notifications_enabled: true })
      },
      "消息来源已保存"
    )
    if (ok) {
      onClose()
      if (draftToken.current) onToken(draftToken.current)
    }
  }
  return (
    <Dialog
      open={open}
      onOpenChange={(value) => {
        if (!value && !pending.has("source-save")) onClose()
      }}
    >
      <DialogContent className="sm:max-w-xl">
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
                : "为应用或 AI 创建独立入口和访问令牌。"}
          </DialogDescription>
        </DialogHeader>
        <form
          onSubmit={(event) => {
            void submit(event)
          }}
        >
          <div className="dialog-form">
            <FieldGroup>
              {kind !== "notification" && (
                <TextField
                  label="来源名称"
                  placeholder={
                    kind === "mail"
                      ? "例如：个人邮箱"
                      : kind === "webhook"
                        ? "例如：ORIS Agent"
                        : "例如：日历"
                  }
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  required
                  maxLength={80}
                />
              )}
              {kind === "mail" && (
                <>
                  <div className="form-columns">
                    <TextField
                      label="IMAP 服务器"
                      placeholder="imap.example.com"
                      value={host}
                      onChange={(event) => setHost(event.target.value)}
                      required
                      spellCheck={false}
                    />
                    <NumberField
                      label="TLS 端口"
                      value={port}
                      onValueChange={(value) => setPort(value)}
                      min={1}
                      max={65535}
                      required
                    />
                  </div>
                  <TextField
                    label="邮箱账号"
                    value={username}
                    onChange={(event) => setUsername(event.target.value)}
                    required
                    autoComplete="username"
                    placeholder="you@example.com"
                  />
                  <ChoiceField
                    label="授权码保存方式"
                    value={credentialMode}
                    onChange={setCredentialMode}
                    options={[
                      { value: "keychain", label: "直接填写（保存到系统凭据库）" },
                      { value: "env", label: "使用 .env 变量" },
                    ]}
                  />
                  {credentialMode === "keychain" && (
                    <TextField
                      label="授权码或应用密码"
                      value={password}
                      onChange={(event) => setPassword(event.target.value)}
                      type="password"
                      autoComplete="new-password"
                      placeholder={
                        source?.config.password_configured
                          ? "已配置，留空保留"
                          : "填写邮箱专用授权码"
                      }
                      description="部分邮箱需要专用授权码，不是网页登录密码。保存到 系统凭据库。"
                    />
                  )}
                  <div className="form-columns">
                    <TextField
                      label="接收文件夹"
                      value={mailbox}
                      onChange={(event) => setMailbox(event.target.value)}
                      required
                    />
                    {credentialMode === "env" && (
                      <TextField
                        label=".env 授权码变量"
                        value={secretEnv}
                        onChange={(event) => setSecretEnv(event.target.value)}
                        required
                        pattern="ORIS_[A-Za-z0-9_]+"
                        spellCheck={false}
                        description="例如 ORIS_WORK_MAIL_PASSWORD；多个邮箱使用不同变量名"
                      />
                    )}
                  </div>
                </>
              )}
              {kind === "notification" && (
                <AppPicker
                  value={bundleId}
                  onSelect={(app) => {
                    setBundleId(app.bundle_id)
                    setName(app.name)
                  }}
                  selectedApp={
                    bundleId
                      ? { bundle_id: bundleId, name: name || bundleId }
                      : undefined
                  }
                  excluded={snapshot.sources
                    .filter(
                      (item) =>
                        item.kind === "notification" && item.id !== source?.id
                    )
                    .map((item) => String(item.config.bundle_id || ""))}
                />
              )}
              <details className="source-options">
                <summary>更多设置（选填）</summary>
                <FieldGroup>
                  {kind === "notification" && (
                    <>
                      <TextField
                        label="显示名称"
                        value={name}
                        onChange={(e) => setName(e.target.value)}
                      />
                      <TextField
                        label="手动填写应用标识"
                        value={bundleId}
                        onChange={(e) => {
                          setBundleId(e.target.value)
                          if (!name) setName(e.target.value)
                        }}
                        description="仅在应用列表中找不到时使用。"
                      />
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
                    description="逗号分隔，命中后立即入队，不打断当前播放；仍遵守过滤、在场与勿扰规则。"
                  />
                </FieldGroup>
                <div className="mt-4">
                  <Preference
                    label="启用这个来源"
                    description="关闭后不再接收此来源的新消息。"
                    checked={enabled}
                    onChange={setEnabled}
                  />
                  <Preference
                    label="使用 AI 整理消息"
                    description="把此来源的原文发送给配置的摘要服务；直接说话请求不会改写。"
                    checked={summary}
                    onChange={setSummary}
                  />
                </div>
                {summary && !snapshot.secret_status.summary && (
                  <p className="form-hint mt-3">
                    摘要 AI 尚未配置。消息会保存，等待配置完成后重试摘要。
                  </p>
                )}
              </details>
            </FieldGroup>
          </div>

          <DialogFooter className="mt-6">
            <Button
              type="button"
              variant="outline"
              onClick={onClose}
              disabled={pending.has("source-save")}
            >
              取消
            </Button>
            <BusyButton
              type="submit"
              disabled={
                kind === "notification" && (!bundleId.trim() || !name.trim())
              }
              busy={pending.has("source-save")}
            >
              保存来源
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function ConnectionsPage({
  initialSection = "webhook",
  onBlockingChange,
}: {
  initialSection?: string
  onBlockingChange?: (blocked: boolean) => void
}) {
  const { snapshot, perform, pending, confirm, saveSettings } = useWorkspace()
  const [tab, setTab] = useState<SourceKind>(
    ["webhook", "mail", "notification"].includes(initialSection)
      ? (initialSection as SourceKind)
      : "webhook"
  )
  const [editor, setEditor] = useState<{
    source: Source | null
    kind: SourceKind
  } | null>(null)
  const [token, setToken] = useState<string | null>(null)
  const serverHost =
    snapshot.settings.server.host === "0.0.0.0"
      ? "127.0.0.1"
      : snapshot.settings.server.host
  const baseUrl = `http://${serverHost}:${snapshot.settings.server.port}`
  const sources = snapshot.sources.filter((source) => source.kind === tab)
  const Icon = kindIcons[tab]
  const access = snapshot.diagnostics.notification_access
  const copy = (text: string) => {
    void perform("copy", () => navigator.clipboard.writeText(text), "已复制")
  }
  useEffect(() => {
    onBlockingChange?.(Boolean(editor || token))
  }, [editor, token, onBlockingChange])
  useEffect(() => () => onBlockingChange?.(false), [onBlockingChange])
  const sourceRows = sources.length ? (
    sources.map((source) => {
      const status =
        source.kind === "mail"
          ? snapshot.diagnostics.mail[source.id] ||
            (source.config.password_configured
              ? "已配置，等待同步"
              : "等待填写邮箱授权码")
          : source.kind === "notification"
            ? String(source.config.bundle_id || "未配置应用")
            : source.token_hint
              ? `令牌 ···${source.token_hint}`
              : "需要生成访问令牌"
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
                ? "系统凭据库暂不可读，无需重新填写授权码"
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
                      "系统凭据库访问已恢复"
                    )
                  }
                >
                  恢复授权码访问
                </BusyButton>
              )}
            {source.kind === "mail" &&
              source.enabled &&
              !snapshot.onboarding?.mail_tested[source.id] && (
                <p>保存授权码后，请点击测试完成连接验证。</p>
              )}
          </div>
          <div className="source-row-actions">
            {source.kind === "mail" && (
              <BusyButton
                variant="ghost"
                size="sm"
                busy={pending.has(`test:${source.id}`)}
                onClick={() => {
                  void perform(
                    `test:${source.id}`,
                    () => api.test("mail", source.id),
                    (result) => String(result || "邮箱连接测试完成")
                  )
                }}
              >
                测试
              </BusyButton>
            )}
            {source.kind === "webhook" && (
              <Button
                variant="ghost"
                size="icon"
                aria-label={`重新生成 ${source.name} 的令牌`}
                title="重新生成令牌"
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
              title="编辑来源"
              onClick={() => setEditor({ source, kind: tab })}
            >
              <Settings2 />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label={`删除 ${source.name}`}
              title="删除来源"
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
            ? "连接的应用"
            : tab === "mail"
              ? "连接的邮箱"
              : "选定的通知应用"}
        </EmptyTitle>
        <EmptyDescription>
          {tab === "webhook"
            ? "让 ORIS、脚本或其他应用，直接把要说的话交给这里。"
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
            <TabsTrigger value="webhook">应用与 AI</TabsTrigger>
          </TabsList>
          <Button
            variant="outline"
            size="sm"
            onClick={() => setEditor({ source: null, kind: tab })}
          >
            <Plus data-icon="inline-start" />
            添加
          </Button>
        </div>
        <TabsContent value={tab}>
          <p className="source-description">
            {tab === "webhook"
              ? "连接应用或 AI，让外部请求进入播报队列。"
              : tab === "mail"
                ? "连接邮箱，只接收后续新邮件。"
                : "选择应用，接收它们发出的系统通知；未发出通知的应用消息不在监听范围内。"}
          </p>
          {tab === "webhook" && (
            <Alert>
              <Radio />
              <AlertTitle>
                {snapshot.diagnostics.api_running
                  ? "本地接口运行中"
                  : snapshot.settings.server.enabled
                    ? "本地接口未就绪"
                    : "本地接口已关闭"}
              </AlertTitle>
              <AlertDescription>
                <span className="font-mono">{baseUrl}</span>
                {snapshot.diagnostics.api_error && (
                  <span className="mt-1 block">
                    {snapshot.diagnostics.api_error}
                  </span>
                )}
                {snapshot.settings.server.host === "0.0.0.0" && (
                  <span className="mt-1 block">
                    已允许局域网访问；其他设备请使用这台电脑 的局域网地址。
                  </span>
                )}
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
              {access.available !== true && (
                <Alert className="mt-4">
                  <CircleAlert />
                  <AlertTitle>通知读取尚未可用</AlertTitle>
                  <AlertDescription>
                    {String(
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
          {sourceRows}
          {tab === "webhook" && (
            <details className="source-options source-api-help">
              <summary>接入方式与调用示例</summary>
              <div className="endpoint-list">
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
                    copy(
                      `curl '${baseUrl}/v1/speak' -H 'Authorization: Bearer <TOKEN>' -H 'Content-Type: application/json' -d '{"text":"部署已完成，有一个结果需要你确认。","event_id":"deploy-001"}'`
                    )
                  }
                >
                  <Copy data-icon="inline-start" />
                  复制示例
                </Button>
              </div>
              <pre className="code-block">{`POST ${baseUrl}/v1/speak\nAuthorization: Bearer <TOKEN>\nContent-Type: application/json\n\n{\n  "text": "部署已完成，有一个结果需要你确认。",\n  "event_id": "deploy-001"\n}`}</pre>
              <p className="form-hint mt-3">
                返回 202 和 job_id 代表已保存并入队。相同来源重复使用 event_id
                不会重复播报；播放仍遵守在场与勿扰规则。
              </p>
            </details>
          )}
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
