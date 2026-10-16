export function smsAccessPresentation(access: Record<string, unknown>, unsupported = false, enabled = false) {
  if (unsupported) return { title: "此平台暂不支持短信", detail: "请在 Mac 上使用短信接入。", authorize: false }
  if (access.available === true) return { title: enabled ? "等待新短信" : "读取权限可用", detail: "本机已可读取；iPhone 短信同步需单独开启。", authorize: false }
  if (access.status === "permission_required") return { title: "需要允许读取短信", detail: "在系统设置中允许 ORIS 完全磁盘访问。返回后自动检测。若系统提示需要重新打开，请退出并重新打开 ORIS。", authorize: true }
  if (access.status === "not_found") return { title: "尚未找到信息存储", detail: "先在 Mac「信息」中开启 iPhone 短信同步。", authorize: false }
  if (access.status === "unsupported_schema") return { title: "当前信息格式暂不支持", detail: "暂时无法读取短信，可查看接入说明。", authorize: false }
  if (access.status === "read_error") return { title: "暂时无法读取短信", detail: "稍后会自动重试，可查看接入说明。", authorize: false }
  return { title: "正在检查读取权限", detail: "自动检查不会申请授权或读取短信正文。", authorize: false }
}
