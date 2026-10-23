import { t } from "@/lib/i18n"
import { useLanguage } from "@/lib/use-language"
// Map app events to fixed scripts and show the results of past script runs.
import { useRef, useState, type FormEvent } from "react"
import {
  ArrowRight,
  Code2,
  Plus,
  Settings2,
  Terminal,
  Trash2,
} from "lucide-react"
import { api, type AutomationRule } from "@/lib/api"
import { useWorkspace } from "@/lib/workspace"
import { sortRuns } from "@/lib/automation-runs"
import {
  AutomationHistory,
  AutomationRunRow,
} from "@/components/oris/automation-history"
import { revealInvalidField } from "@/lib/editor-tabs"
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs"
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
  Field,
  FieldDescription,
  FieldGroup,
  FieldLabel,
} from "@/components/ui/field"
import { Textarea } from "@/components/ui/textarea"
import {
  Empty,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
} from "@/components/ui/empty"
import { Switch } from "@/components/ui/switch"
import { Separator } from "@/components/ui/separator"
import { Alert, AlertDescription } from "@/components/ui/alert"
import {
  BusyButton,
  ChoiceField,
  Preference,
  TextField,
  NumberField,
} from "@/components/oris/form-controls"

const triggers = [
  {
    value: "message.received",
    get label() {
      return t("收到新消息")
    },
  },
  {
    value: "summary.ready",
    get label() {
      return t("摘要已准备好")
    },
  },
  {
    value: "speech.completed",
    get label() {
      return t("播报完成")
    },
  },
  {
    value: "presence.returned",
    get label() {
      return t("本人回到电脑前")
    },
  },
]

// Edit fixed script settings. Message content never becomes an executable command.
function RuleEditor({
  rule: original,
  onClose,
}: {
  rule: AutomationRule | null
  onClose: () => void
}) {
  useLanguage()

  const origin = useRef<HTMLElement | null>(
    document.activeElement instanceof HTMLElement
      ? document.activeElement
      : null
  )
  const [closing, setClosing] = useState(false)
  const close = () => setClosing(true)
  const { snapshot, perform, pending } = useWorkspace()
  const [rule, setRule] = useState<AutomationRule>(
    original || {
      id: "",
      name: "",
      trigger: "speech.completed",
      source_id: null,
      enabled: false,
      executable: "",
      args: [],
      timeout_seconds: 30,
    }
  )
  const [section, setSection] = useState("basic")
  const [invalid, setInvalid] = useState(false)
  const [args, setArgs] = useState(rule.args.join("\n"))
  const save = async (event: FormEvent) => {
    event.preventDefault()
    const ok = await perform(
      "automation-save",
      () =>
        api.automation({
          ...rule,
          source_id:
            rule.trigger === "presence.returned" ? null : rule.source_id,
          args: args.split("\n").filter((line) => line.length > 0),
        }),
      t("自动化已保存")
    )
    if (ok) close()
  }
  return (
    <Dialog
      open={!closing}
      onOpenChange={(open) => {
        if (!open && !pending.has("automation-save")) close()
      }}
    >
      <DialogContent
        className="mail-source-dialog sm:max-w-xl"
        onCloseAutoFocus={(event) => {
          event.preventDefault()
          origin.current?.focus()
          onClose()
        }}
      >
        <DialogHeader>
          <DialogTitle>
            {original ? t("编辑自动化") : t("添加自动化")}
          </DialogTitle>
          <DialogDescription>
            {t(
              "在指定事件发生时执行固定程序，消息内容通过 JSON 标准输入传入。"
            )}
          </DialogDescription>
        </DialogHeader>
        <form
          onInvalidCapture={(event) => {
            setInvalid(true)
            revealInvalidField(event, setSection)
          }}
          onSubmit={(event) => {
            void save(event)
          }}
        >
          <div className="dialog-form">
            <Tabs
              className="editor-tabs"
              value={section}
              onValueChange={setSection}
            >
              <TabsList variant="line" aria-label={t("自动化设置")}>
                <TabsTrigger
                  value="basic"
                  id="automation-basic-tab"
                  aria-controls="automation-basic-panel"
                >
                  {t("基本设置")}
                </TabsTrigger>
                <TabsTrigger
                  value="advanced"
                  id="automation-advanced-tab"
                  aria-controls="automation-advanced-panel"
                >
                  {t("参数与高级设置")}
                </TabsTrigger>
              </TabsList>
              {invalid && (
                <p className="form-hint" role="alert">
                  {t("请检查当前页中未填写或超出范围的项目。")}
                </p>
              )}
              <FieldGroup>
                <div
                  className="flex flex-col gap-5"
                  id="automation-basic-panel"
                  role="tabpanel"
                  aria-labelledby="automation-basic-tab"
                  data-form-section="basic"
                  hidden={section !== "basic"}
                >
                  <TextField
                    label={t("名称")}
                    value={rule.name}
                    onChange={(event) =>
                      setRule({ ...rule, name: event.target.value })
                    }
                    required
                    maxLength={80}
                    placeholder={t("例如：播报完成后更新工作灯")}
                  />
                  <div className="form-columns">
                    <ChoiceField
                      label={t("触发事件")}
                      value={rule.trigger}
                      onChange={(trigger) =>
                        setRule({
                          ...rule,
                          trigger,
                          source_id:
                            trigger === "presence.returned"
                              ? null
                              : rule.source_id,
                        })
                      }
                      options={triggers}
                    />
                    {rule.trigger !== "presence.returned" && (
                      <ChoiceField
                        label={t("限定来源")}
                        disabled={rule.trigger === "presence.returned"}
                        value={
                          rule.trigger === "presence.returned"
                            ? "all"
                            : rule.source_id || "all"
                        }
                        onChange={(source_id) =>
                          setRule({
                            ...rule,
                            source_id: source_id === "all" ? null : source_id,
                          })
                        }
                        options={[
                          { value: "all", label: t("所有来源") },
                          ...snapshot.sources.map((source) => ({
                            value: source.id,
                            label: source.name,
                          })),
                        ]}
                      />
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-3">
                    <BusyButton
                      type="button"
                      variant="outline"
                      busy={pending.has("choose-script")}
                      onClick={() =>
                        void perform("choose-script", async () => {
                          const selected = await api.chooseScript()
                          if (selected.path)
                            setRule((current) => ({
                              ...current,
                              executable: selected.path!,
                              name:
                                current.name ||
                                selected.path!.split("/").pop() ||
                                t("自动化"),
                            }))
                        })
                      }
                    >
                      {t("选择脚本或程序")}
                    </BusyButton>
                    <span className="form-hint break-all">
                      {rule.executable || t("尚未选择文件")}
                    </span>
                  </div>
                </div>
                <div
                  id="automation-advanced-panel"
                  role="tabpanel"
                  aria-labelledby="automation-advanced-tab"
                  data-form-section="advanced"
                  hidden={section !== "advanced"}
                >
                  <FieldGroup>
                    <TextField
                      label={t("手动填写程序路径")}
                      value={rule.executable}
                      onChange={(event) =>
                        setRule({ ...rule, executable: event.target.value })
                      }
                      required
                      pattern="/.*"
                      placeholder="/absolute/path/to/script"
                      spellCheck={false}
                      description={t(
                        "脚本需要可执行权限和正确的解释器声明；不会自动交给 Shell 解析。"
                      )}
                    />
                    <Field>
                      <FieldLabel htmlFor="automation-args">
                        {t("固定参数")}
                      </FieldLabel>
                      <Textarea
                        id="automation-args"
                        value={args}
                        onChange={(event) => setArgs(event.target.value)}
                        rows={3}
                        spellCheck={false}
                        placeholder={t("每行一个参数，可留空")}
                      />
                      <FieldDescription>
                        {t("参数按原值传入，不执行变量替换或命令插值。")}
                      </FieldDescription>
                    </Field>
                    <NumberField
                      label={t("最长执行时间（秒）")}
                      value={rule.timeout_seconds}
                      onValueChange={(value) =>
                        setRule({
                          ...rule,
                          timeout_seconds: value,
                        })
                      }
                      min={1}
                      max={120}
                      required
                    />
                  </FieldGroup>
                </div>
              </FieldGroup>
            </Tabs>
            <Preference
              label={t("启用这条自动化")}
              description={t("开启后符合条件的事件会自动运行此程序。")}
              checked={rule.enabled}
              onChange={(enabled) => setRule({ ...rule, enabled })}
            />
          </div>

          <DialogFooter className="mt-6">
            <Button
              variant="outline"
              type="button"
              onClick={close}
              disabled={pending.has("automation-save")}
            >
              {t("取消")}
            </Button>
            <BusyButton
              type="submit"
              busy={pending.has("automation-save")}
              disabled={!rule.executable.trim()}
            >
              {t("保存自动化")}
            </BusyButton>
          </DialogFooter>
        </form>
      </DialogContent>
    </Dialog>
  )
}

export function AutomationsPage() {
  useLanguage()

  const { snapshot, pending, perform, confirm } = useWorkspace()
  const [editor, setEditor] = useState<{ rule: AutomationRule | null } | null>(
    null
  )
  const latest = sortRuns(snapshot.automation_runs)[0]
  return (
    <div className="content-page">
      <div className="flex items-start justify-between gap-4">
        <div>
          <h2 className="section-heading">{t("让消息带动下一步")}</h2>
          <p className="section-description">
            {t("调用你明确配置的本机程序，把重复动作交给事件。")}
          </p>
        </div>
        <Button variant="outline" onClick={() => setEditor({ rule: null })}>
          <Plus data-icon="inline-start" />
          {t("添加规则")}
        </Button>
      </div>
      <Alert>
        <Terminal />
        <AlertDescription>
          {t(
            "只运行固定的程序路径与参数。原始消息、摘要或 AI 回复均不会被当作命令执行。"
          )}
        </AlertDescription>
      </Alert>
      {snapshot.automations.length === 0 ? (
        <Empty className="min-h-64">
          <EmptyHeader>
            <EmptyMedia variant="icon">
              <Code2 />
            </EmptyMedia>
            <EmptyTitle>{t("还没有自动化规则")}</EmptyTitle>
            <EmptyDescription>
              {t("例如，收到消息时更新状态灯，或播报完成后运行自己的脚本。")}
            </EmptyDescription>
          </EmptyHeader>
          <Button variant="outline" onClick={() => setEditor({ rule: null })}>
            {t("创建第一条规则")}
            <ArrowRight data-icon="inline-end" />
          </Button>
        </Empty>
      ) : (
        <div className="mt-5">
          {snapshot.automations.map((rule) => (
            <div className="source-row" key={rule.id}>
              <div className="source-row-icon">
                <Terminal />
              </div>
              <div className="source-row-copy">
                <strong>{rule.name}</strong>
                <p>
                  {triggers.find((trigger) => trigger.value === rule.trigger)
                    ?.label || rule.trigger}{" "}
                  ·{" "}
                  {rule.source_id
                    ? snapshot.sources.find(
                        (source) => source.id === rule.source_id
                      )?.name || t("来源已删除")
                    : t("所有来源")}
                </p>
                <p className="font-mono">{rule.executable}</p>
              </div>
              <div className="source-row-actions">
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={t("编辑 {0}", [rule.name])}
                  onClick={() => setEditor({ rule })}
                >
                  <Settings2 />
                </Button>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={t("删除 {0}", [rule.name])}
                  onClick={() =>
                    confirm({
                      title: t("删除“{0}”？", [rule.name]),
                      description: t(
                        "此规则将停止触发，已经发生的执行记录按数据保留规则处理。"
                      ),
                      label: t("删除规则"),
                      destructive: true,
                      onConfirm: () =>
                        api.deleteAutomation(rule.id, rule.revision ?? 0),
                    })
                  }
                >
                  <Trash2 />
                </Button>
                <Switch
                  aria-label={t("启用 {0}", [rule.name])}
                  checked={rule.enabled}
                  disabled={pending.has(`automation:${rule.id}`)}
                  onCheckedChange={(enabled) => {
                    void perform(`automation:${rule.id}`, () =>
                      api.automation({ ...rule, enabled })
                    )
                  }}
                />
              </div>
            </div>
          ))}
        </div>
      )}
      {latest && (
        <>
          <Separator className="form-separator" />
          <div className="flex items-center justify-between gap-3">
            <h3 className="section-heading">{t("最近一次执行")}</h3>
            <AutomationHistory />
          </div>
          <AutomationRunRow key={latest.id} run={latest} />
        </>
      )}
      {editor && (
        <RuleEditor
          key={editor.rule?.id || "new"}
          rule={editor.rule}
          onClose={() => setEditor(null)}
        />
      )}
    </div>
  )
}
