// Present one-click MCP stdio configuration for Claude Code, Codex, Cursor and other AI agents.
import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
import { Button } from "@/components/ui/button"
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@/components/ui/sheet"
import { Bot, Copy } from "lucide-react"
import { useState } from "react"

const MCP_CONFIG_SNIPPET = JSON.stringify(
  {
    mcpServers: {
      oris: {
        command: "oris",
        args: ["mcp"],
      },
    },
  },
  null,
  2
)

export function McpSetupSheet() {
  useLanguage()
  const [open, setOpen] = useState(false)
  const [copied, setCopied] = useState("")

  return (
    <Sheet
      open={open}
      onOpenChange={(next) => {
        setOpen(next)
        if (!next) setCopied("")
      }}
    >
      <SheetTrigger asChild>
        <Button variant="outline" size="sm">
          <Bot data-icon="inline-start" />
          {t("MCP 接入")}
        </Button>
      </SheetTrigger>
      <SheetContent className="info-sheet">
        <SheetHeader className="pr-12">
          <SheetTitle>{t("MCP Server（AI Agent 接入）")}</SheetTitle>
          <SheetDescription>
            {t(
              "通过内置的 oris mcp 命令接入 Claude Code、Codex、Cursor 等支持 MCP 的工具，走本机私有控制通道，无需额外暴露端口。"
            )}
          </SheetDescription>
        </SheetHeader>
        <div className="info-sheet-body space-y-5">
          <div>
            <div className="mb-2 flex items-center justify-between gap-2">
              <h3 className="section-heading mb-0">{t("客户端配置片段")}</h3>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() =>
                  void navigator.clipboard
                    .writeText(MCP_CONFIG_SNIPPET)
                    .then(() => setCopied(t("已复制")))
                    .catch(() => setCopied(t("复制失败，请选择代码手动复制。")))
                }
              >
                <Copy data-icon="inline-start" />
                {t("复制配置")}
              </Button>
            </div>
            {copied && (
              <p className="form-hint mb-2" role="status">
                {copied}
              </p>
            )}
            <pre className="code-block">
              <code>{MCP_CONFIG_SNIPPET}</code>
            </pre>
          </div>
          <div>
            <h3 className="section-heading">{t("已暴露的 MCP 工具")}</h3>
            <div className="endpoint-list">
              <div className="endpoint-row">
                <code>oris_speak</code>
                <span>{t("直接播报或字幕提示一段话")}</span>
              </div>
              <div className="endpoint-row">
                <code>oris_create_reminder</code>
                <span>{t("创建定时提醒（支持 RFC3339 或时间戳）")}</span>
              </div>
              <div className="endpoint-row">
                <code>oris_list_reminders</code>
                <span>{t("查看待处理的提醒与提醒计划")}</span>
              </div>
              <div className="endpoint-row">
                <code>oris_presence_status</code>
                <span>{t("查询在场、静音、会议保护与待播数量")}</span>
              </div>
              <div className="endpoint-row">
                <code>oris_playback_control</code>
                <span>{t("执行检查播报、暂停、继续、跳过或静音")}</span>
              </div>
              <div className="endpoint-row">
                <code>oris_reminder_action</code>
                <span>{t("对单次提醒执行延后、已处理或取消")}</span>
              </div>
            </div>
          </div>
        </div>
      </SheetContent>
    </Sheet>
  )
}
