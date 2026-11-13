import { t } from "@/lib/i18n"
// Define page and settings-section metadata used by the workspace navigation.
import { Bell, History, Inbox, Plug, Settings, Workflow } from "lucide-react"

export const pages = [
  {
    id: "inbox",
    get title() {
      return t("待播消息")
    },
    get description() {
      return t("让 ORIS 把新消息和离开期间的事情说给你听。")
    },
    icon: Inbox,
  },
  {
    id: "reminders",
    get title() {
      return t("提醒")
    },
    get description() {
      return t("记下一件事，在合适的时候提醒你。")
    },
    icon: Bell,
  },
  {
    id: "history",
    get title() {
      return t("播报记录")
    },
    get description() {
      return t("每次提醒，都有迹可循。")
    },
    icon: History,
  },
  {
    id: "connections",
    get title() {
      return t("接入")
    },
    get description() {
      return t("把你关心的消息，汇集到同一个地方。")
    },
    icon: Plug,
  },
  {
    id: "automations",
    get title() {
      return t("自动化")
    },
    get description() {
      return t("消息到达之后，交给你熟悉的工具。")
    },
    icon: Workflow,
  },
  {
    id: "settings",
    get title() {
      return t("设置")
    },
    get description() {
      return t("调整声音、在场感知与提醒习惯。")
    },
    icon: Settings,
  },
]
