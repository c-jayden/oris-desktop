import { httpSpeechExample } from "@/lib/http-examples"
import { appLocale, t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Create and edit message sources: notifications, email, and external requests.
import {
  BusyButton,
  ChoiceField,
  Preference,
} from "@/components/oris/form-controls"
import { MailReview, type ReviewDraft } from "@/components/oris/mail-review"
import { SmsSettings } from "@/components/oris/sms-settings"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@/components/ui/sheet"
import { Switch } from "@/components/ui/switch"
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { api, type Source, type SourceKind } from "@/lib/api"
import { notificationAccessMessage } from "@/lib/notification-access"
import { sourceReady } from "@/lib/onboarding"
import { useWorkspace } from "@/lib/workspace"
import {
  Bell,
  CircleAlert,
  Copy,
  Mail,
  MessageSquareText,
  Plus,
  Radio,
  Settings2,
  Trash2,
  Webhook,
} from "lucide-react"
import { ConnectionSettings } from "@/components/oris/connection-settings"
import { McpSetupSheet } from "@/components/oris/mcp-setup-sheet"
import { useCallback, useEffect, useState } from "react"

import { SourceEditor } from "@/components/oris/source-editor"

const kindIcons = {
  webhook: Webhook,
  mail: Mail,
  notification: Bell,
  sms: MessageSquareText,
}
export function ConnectionsPage({
  onConfigureSms,
  reviewResume,
  onConfigureReview,
  onReviewDraftChange,
  onViewReviewSummary,
  initialSection = "",
  onBlockingChange,
}: {
  onViewReviewSummary?: (id: string) => void
  reviewResume?: ReviewDraft | null
  onConfigureReview?: (draft: ReviewDraft) => void
  onReviewDraftChange?: (draft: ReviewDraft) => void
  onConfigureSms?: () => void
  initialSection?: string
  onBlockingChange?: (blocked: boolean) => void
}) {
  useLanguage()

  const { snapshot, perform, pending, confirm, saveSettings } = useWorkspace()
  const [tab, setTab] = useState<SourceKind>(() => {
    const isSourceTab = (value: string | null): value is SourceKind =>
      value !== null &&
      ["notification", "mail", "webhook", "sms"].includes(value)
    if (initialSection === "mail-review") return "mail"
    if (isSourceTab(initialSection)) return initialSection
    try {
      const remembered = localStorage.getItem("oris-connections-tab")
      if (isSourceTab(remembered)) return remembered
    } catch {
      /* Storage can be unavailable; navigation still works. */
    }
    return "notification"
  })
  useEffect(() => {
    try {
      localStorage.setItem("oris-connections-tab", tab)
    } catch {
      /* Optional UI preference. */
    }
  }, [tab])
  const [editor, setEditor] = useState<{
    source: Source | null
    kind: SourceKind
  } | null>(null)
  const [token, setToken] = useState<string | null>(null)
  const [connectionOpen, setConnectionOpen] = useState(false)
  const [helpOpen, setHelpOpen] = useState(false)
  const [historyOpen, setHistoryOpen] = useState(false)
  const [reviewLaunchPending, setReviewLaunchPending] = useState(
    initialSection === "mail-review"
  )
  const onReviewOpenChange = useCallback((value: boolean) => {
    setHistoryOpen(value)
    if (value) setReviewLaunchPending(false)
  }, [])
  const [exampleCopy, setExampleCopy] = useState("")
  const [exampleRequestId, setExampleRequestId] = useState(() =>
    crypto.randomUUID()
  )
  const openExamples = (open: boolean) => {
    setHelpOpen(open)
    setExampleCopy("")
    if (open) setExampleRequestId(crypto.randomUUID())
  }
  const revealToken = (value: string) => {
    setExampleRequestId(crypto.randomUUID())
    setToken(value)
  }
  const [selectedInterface, setSelectedInterface] = useState("")
  const addresses = snapshot.diagnostics.api_addresses ?? []
  const address =
    addresses.find(
      (a) => `${a.interface}:${a.address}` === selectedInterface
    ) ?? addresses[0]
  const bound = snapshot.diagnostics.api_bound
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
    void perform("copy", () => navigator.clipboard.writeText(text), t("已复制"))
  }
  useEffect(() => {
    onBlockingChange?.(
      Boolean(editor || token || helpOpen || connectionOpen || historyOpen)
    )
  }, [editor, token, helpOpen, connectionOpen, historyOpen, onBlockingChange])
  useEffect(() => () => onBlockingChange?.(false), [onBlockingChange])
  const addSourceButton = tab !== "sms" && (
    <Button
      variant="outline"
      size="sm"
      onClick={() => setEditor({ source: null, kind: tab })}
    >
      <Plus data-icon="inline-start" />
      {tab === "webhook" ? t("添加来源") : t("添加")}
    </Button>
  )
  const sourceRows = sources.length ? (
    sources.map((source) => {
      const status =
        source.kind === "mail"
          ? !source.enabled
            ? t("已停用")
            : snapshot.diagnostics.mail[source.id] ||
              (source.config.password_configured
                ? t("已配置，等待同步")
                : t("等待填写邮箱授权码"))
          : source.kind === "notification"
            ? String(source.config.bundle_id || t("未配置应用"))
            : source.config.last_received_at
              ? t("最近接收：{0}", [
                  new Date(
                    Number(source.config.last_received_at)
                  ).toLocaleString(appLocale()),
                ])
              : t("尚未收到请求")
      return (
        <div className="source-row" key={source.id}>
          <div className="source-row-icon">
            <Icon />
          </div>
          <div className="source-row-copy">
            <div className="flex items-center gap-2">
              <strong>{source.name}</strong>
              {sourceReady(snapshot, source) && (
                <Badge variant="success">{t("已就绪")}</Badge>
              )}
              {source.kind === "notification" &&
                source.config.sender_only === true && (
                  <Badge variant="secondary">{t("仅播报发件人")}</Badge>
                )}
              {source.summary_enabled && source.config.sender_only !== true && (
                <Badge variant="secondary">{t("AI 摘要")}</Badge>
              )}
            </div>
            <p>
              {source.config.credential_unavailable
                ? snapshot.configuration
                  ? t("旧授权码待迁移，也可以在编辑中重新填写")
                  : t("系统凭据库暂不可读，无需重新填写授权码")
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
                      snapshot.configuration
                        ? t("旧授权码已迁移")
                        : t("系统凭据库访问已恢复")
                    )
                  }
                >
                  {snapshot.configuration
                    ? t("迁移旧授权码")
                    : t("恢复授权码访问")}
                </BusyButton>
              )}
            {source.kind === "mail" &&
              source.enabled &&
              !snapshot.onboarding?.mail_tested[source.id] && (
                <p>{t("请在编辑邮箱中验证连接并保存配置。")}</p>
              )}
          </div>
          <div className="source-row-actions">
            {source.kind === "webhook" && (
              <Button
                variant="ghost"
                size="sm"
                aria-label={t("查看 {0} 的令牌", [source.name])}
                onClick={() =>
                  void perform(`token:${source.id}`, async () => {
                    const result = await api.sourceToken(source.id)
                    revealToken(result.token)
                  })
                }
              >
                <Copy data-icon="inline-start" />
                {t("令牌与示例")}
              </Button>
            )}
            <Button
              variant="ghost"
              size="icon"
              aria-label={t("编辑 {0}", [source.name])}
              onClick={() => setEditor({ source, kind: tab })}
            >
              <Settings2 />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              aria-label={t("删除 {0}", [source.name])}
              onClick={() =>
                confirm({
                  title: t("删除“{0}”？", [source.name]),
                  description: t(
                    "将停止接收这个来源的消息，并撤销它的访问令牌。已有记录按保留期限清理。"
                  ),
                  label: t("删除来源"),
                  destructive: true,
                  onConfirm: () =>
                    api.deleteSource(source.id, source.revision ?? 0),
                })
              }
            >
              <Trash2 />
            </Button>
            <Switch
              aria-label={t("启用 {0}", [source.name])}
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
    <Empty className="connection-empty">
      <EmptyHeader>
        <EmptyMedia variant="icon">
          <Icon />
        </EmptyMedia>
        <EmptyTitle>
          {t("还没有")}
          {tab === "webhook"
            ? t("外部请求来源")
            : tab === "mail"
              ? t("连接的邮箱")
              : t("选定的通知应用")}
        </EmptyTitle>
        <EmptyDescription>
          {tab === "webhook"
            ? t("为调用方创建来源并获取访问令牌。")
            : tab === "mail"
              ? t("支持使用 IMAP 与授权码的邮箱，只接收新的邮件。")
              : t("选择需要提醒的应用，让 ORIS 在合适的时候说给你听。")}
        </EmptyDescription>
      </EmptyHeader>
      {addSourceButton}
    </Empty>
  )
  return (
    <div className="content-page connections-page">
      <Tabs value={tab} onValueChange={(value) => setTab(value as SourceKind)}>
        <div className="source-toolbar">
          <TabsList className="reading-segment" aria-label={t("消息来源类型")}>
            <TabsTrigger value="notification">{t("系统通知")}</TabsTrigger>
            <TabsTrigger value="mail">{t("邮箱")}</TabsTrigger>
            <TabsTrigger value="sms">{t("短信")}</TabsTrigger>
            <TabsTrigger value="webhook">{t("外部与 Agent")}</TabsTrigger>
          </TabsList>
          <div className="ml-auto flex min-w-0 flex-wrap items-center justify-end gap-2">
            {tab === "mail" && (
              <MailReview
                sources={snapshot.sources.filter(
                  (source) => source.kind === "mail"
                )}
                onOpenChange={onReviewOpenChange}
                resume={reviewResume}
                onConfigure={onConfigureReview}
                onDraftChange={onReviewDraftChange}
                openOnMount={reviewLaunchPending}
                onViewSummary={onViewReviewSummary}
              />
            )}

            {tab === "webhook" && <McpSetupSheet />}
            {tab === "webhook" && (
              <Sheet open={helpOpen} onOpenChange={openExamples}>
                <SheetTrigger asChild>
                  <Button variant="ghost" size="sm">
                    {t("接入方式与调用示例")}
                  </Button>
                </SheetTrigger>
                <SheetContent className="info-sheet">
                  <SheetHeader className="pr-12">
                    <SheetTitle>{t("接入方式与调用示例")}</SheetTitle>
                    <SheetDescription>
                      {t(
                        "使用对应来源的访问令牌接入；示例使用本机地址，不包含已保存的秘密。"
                      )}
                      {!snapshot.diagnostics.api_running &&
                        t(" 接口尚未监听，当前仅显示配置示例。")}
                    </SheetDescription>
                  </SheetHeader>
                  <div className="info-sheet-body">
                    {" "}
                    <div className="endpoint-list">
                      <div className="endpoint-row">
                        <code>POST /v1/speak</code>
                        <span>{t("原文进入播报队列")}</span>
                      </div>
                      <div className="endpoint-row">
                        <code>POST /v1/events</code>
                        <span>{t("接收消息，按来源规则整理")}</span>
                      </div>
                      <div className="endpoint-row">
                        <code>GET /v1/jobs/&#123;id&#125;</code>
                        <span>{t("查询播放状态与等待原因")}</span>
                      </div>
                      <div className="endpoint-row">
                        <code>POST /v1/jobs/&#123;id&#125;/cancel</code>
                        <span>{t("取消此来源自己的任务")}</span>
                      </div>
                    </div>
                    <div className="mb-3 flex items-center justify-between">
                      <h3 className="section-heading mb-0">{t("直接说话")}</h3>
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() =>
                          void navigator.clipboard
                            .writeText(
                              httpSpeechExample(
                                baseUrl,
                                "<TOKEN>",
                                exampleRequestId
                              )
                            )
                            .then(() => setExampleCopy(t("已复制")))
                            .catch(() =>
                              setExampleCopy(
                                t("复制失败，请选择代码手动复制。")
                              )
                            )
                        }
                      >
                        <Copy data-icon="inline-start" />
                        {t("复制示例")}
                      </Button>
                    </div>
                    {exampleCopy && (
                      <p className="form-hint mb-2" role="status">
                        {exampleCopy}
                      </p>
                    )}
                    <pre className="code-block">
                      {httpSpeechExample(baseUrl, "<TOKEN>", exampleRequestId)}
                    </pre>
                    <p className="form-hint mt-3">
                      {t(
                        "返回 202 和 job_id 只代表已接收。查询 playback_completed 和 completed_at 确认播放；在场、静音和勿扰仍会影响何时播报。"
                      )}
                    </p>
                    <p className="form-hint mt-3">
                      {t(
                        "同一件事重试，复用相同 ID 和内容；另一件事请重新打开示例，生成新 ID。长期接入请使用调用方稳定的事件 ID。"
                      )}
                    </p>
                    <p className="form-hint mt-3">
                      {t(
                        "通用来源默认不做 AI 整理或消息合并。/v1/speak 始终逐字播报；/v1/events 按来源开关整理，未启用 AI 时保留消息但不自动朗读正文。"
                      )}
                    </p>
                  </div>
                </SheetContent>
              </Sheet>
            )}
            {sources.length > 0 && addSourceButton}
          </div>
        </div>
        <TabsContent value={tab}>
          <p className="source-description">
            {tab === "webhook"
              ? t("接收脚本、应用和 AI 发来的消息。")
              : tab === "sms"
                ? t("接收新的服务短信和验证码，不导入聊天历史。")
                : tab === "mail"
                  ? t("连接邮箱，只接收后续新邮件。")
                  : t(
                      "选择应用，接收它们发出的系统通知；未发出通知的应用消息不在监听范围内。"
                    )}
          </p>
          {tab === "webhook" && (
            <Alert className="connection-service-card">
              <Radio aria-hidden="true" />
              <AlertTitle>
                {snapshot.diagnostics.api_running
                  ? t("本地接口运行中")
                  : snapshot.settings.server.enabled
                    ? t("本地接口未就绪")
                    : t("本地接口已关闭")}
              </AlertTitle>

              <AlertDescription>
                {snapshot.diagnostics.api_running && bound ? (
                  <>
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-mono">
                        http://127.0.0.1:{bound.port}
                      </span>
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => copy(`http://127.0.0.1:${bound.port}`)}
                      >
                        {t("复制本机地址")}
                      </Button>
                    </div>
                    <span>
                      {bound.host === "0.0.0.0"
                        ? t("当前监听：本机与网络接口")
                        : t("当前仅允许本机访问")}
                    </span>
                    {bound.host === "0.0.0.0" &&
                      (address ? (
                        <>
                          <ChoiceField
                            label={t("网络接口")}
                            value={`${address.interface}:${address.address}`}
                            onChange={setSelectedInterface}
                            options={addresses.map((a) => ({
                              value: `${a.interface}:${a.address}`,
                              label: `${a.interface} · ${a.address}`,
                            }))}
                          />
                          <div className="flex flex-wrap items-center gap-2">
                            <span className="font-mono">{address.url}</span>
                            <Button
                              size="sm"
                              variant="outline"
                              onClick={() => copy(address.url)}
                            >
                              {t("复制网络地址")}
                            </Button>
                          </div>
                          <span>
                            {t(
                              "请选择对方设备可达的接口。同网段、VPN 和防火墙会影响可达性；没有自动修改防火墙或配置公网映射。"
                            )}
                          </span>
                        </>
                      ) : (
                        <span>
                          {t(
                            "已开启网络监听，但未找到可用的非回环 IPv4 地址，请检查网络连接。"
                          )}
                        </span>
                      ))}
                  </>
                ) : (
                  <span>{t("接口尚未监听，当前没有可用的接入地址。")}</span>
                )}
                {snapshot.diagnostics.api_error && (
                  <span className="mt-1 block">
                    {snapshot.diagnostics.api_error}
                  </span>
                )}
                {bound &&
                  (bound.host !== snapshot.settings.server.host ||
                    bound.port !== snapshot.settings.server.port) && (
                    <span>{t("设置正在切换；上方显示当前实际监听地址。")}</span>
                  )}
              </AlertDescription>
              <Sheet open={connectionOpen} onOpenChange={setConnectionOpen}>
                <SheetTrigger asChild>
                  <Button
                    className="connection-card-action"
                    variant="ghost"
                    size="sm"
                  >
                    {t("连接设置")}
                  </Button>
                </SheetTrigger>
                <SheetContent className="info-sheet connection-settings-sheet">
                  <SheetHeader>
                    <SheetTitle>{t("外部请求连接设置")}</SheetTitle>
                    <SheetDescription>
                      {t("接收脚本、应用和 AI 发来的消息。")}
                    </SheetDescription>
                  </SheetHeader>
                  <ConnectionSettings />
                </SheetContent>
              </Sheet>
            </Alert>
          )}
          {tab === "notification" && (
            <>
              <Preference
                label={t("接收系统通知")}
                description={t(
                  "仅采集下面启用的应用。系统能力不足时明确标记，不保证覆盖所有通知。"
                )}
                checked={snapshot.settings.notifications_enabled}
                onChange={(enabled) => {
                  void saveSettings({ notifications_enabled: enabled })
                }}
                disabled={pending.has("settings")}
              />
              {(access.available !== true || access.database === false) && (
                <Alert className="notification-access-alert mt-4">
                  <CircleAlert />
                  <AlertTitle>
                    {access.available === true
                      ? t("通知读取范围有限")
                      : t("通知读取尚未可用")}
                  </AlertTitle>
                  <AlertDescription>
                    {macNotification
                      ? notificationDetail
                      : String(
                          access.message ||
                            (snapshot.capabilities?.notification_status ===
                            "package_identity_required"
                              ? t(
                                  "Windows 通知监听需要带应用身份的安装包，请安装受支持的 ORIS 版本。API 与邮箱仍可正常接入。"
                                )
                              : snapshot.capabilities?.notification_status ===
                                  "denied"
                                ? t(
                                    "系统尚未允许通知监听，请检查系统通知权限。"
                                  )
                                : snapshot.capabilities?.platform === "windows"
                                  ? t(
                                      "当前 Windows 环境尚未提供通知读取能力，可先通过 API 或邮箱接收消息。"
                                    )
                                  : t(
                                      "请在权限设置中检查通知读取所需权限，具体兼容性将在本机检查后显示。"
                                    ))
                        )}
                  </AlertDescription>
                  {macNotification &&
                    (access.database_status === "permission_required" ||
                      access.status === "permission_required") && (
                      <BusyButton
                        className="notification-permission-action"
                        variant="outline"
                        size="sm"
                        busy={pending.has("notification-settings")}
                        onClick={() =>
                          void perform("notification-settings", () =>
                            api.presence("open_full_disk_settings")
                          )
                        }
                      >
                        {t("打开系统设置")}
                      </BusyButton>
                    )}
                </Alert>
              )}
              {snapshot.capabilities?.platform === "windows" && (
                <div className="mt-4 flex flex-wrap gap-2">
                  <BusyButton
                    variant="outline"
                    size="sm"
                    busy={pending.has("notifications-permission")}
                    disabled={
                      snapshot.capabilities.notification_status ===
                      "package_identity_required"
                    }
                    onClick={() =>
                      void perform("notifications-permission", () =>
                        api.presence("request_notifications")
                      )
                    }
                  >
                    {t("允许通知监听")}
                  </BusyButton>
                  <BusyButton
                    variant="ghost"
                    size="sm"
                    busy={pending.has("notifications-settings")}
                    onClick={() =>
                      void perform("notifications-settings", () =>
                        api.presence("open_notifications_settings")
                      )
                    }
                  >
                    {t("打开系统通知设置")}
                  </BusyButton>
                </div>
              )}
            </>
          )}
          {tab === "sms" ? (
            <SmsSettings onConfigureAI={onConfigureSms} />
          ) : (
            sourceRows
          )}
          {tab === "mail" && (
            <p className="connection-note form-hint">
              {t(
                "如果同一邮箱也开启了系统通知，可能收到两份提醒。建议只启用一种来源；无法准确关联时，ORIS 不会按相似文本误删消息。"
              )}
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
          onToken={revealToken}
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
            <DialogTitle>{t("访问令牌")}</DialogTitle>
            <DialogDescription>
              {t(
                "可随时从来源列表查看和复制，不会改变现有连接。播报示例含此令牌，请勿公开分享。"
              )}
            </DialogDescription>
          </DialogHeader>
          <pre className="token-value">{token}</pre>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() => {
                if (token) copy(token)
              }}
            >
              <Copy data-icon="inline-start" />
              {t("复制令牌")}
            </Button>
            <Button
              variant="outline"
              onClick={() => {
                if (token)
                  copy(httpSpeechExample(baseUrl, token, exampleRequestId))
              }}
            >
              <Copy data-icon="inline-start" />
              {t("复制播报示例")}
            </Button>
            <Button onClick={() => setToken(null)}>{t("已保存")}</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  )
}
