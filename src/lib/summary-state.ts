// Map persisted AI attempt and stage information to progress, failure and retry controls.
import type { Job } from "./api"
import { fullTime } from "./presentation"
import { systemText, t } from "./i18n"

export function summaryFeedback(job: Job) {
  if (job.status === "pending_summary" && job.summary_mode === "timeline") {
    return {
      label: t("正在整理返回简报"),
      description: t(
        "整理完成后，将按消息时间连续播报；私密消息只提示应用和发件人。"
      ),
      waitingLabel: t("正在整理返回简报"),
      error: null,
      stopped: false,
      running: true,
      canRetry: false,
    }
  }
  const retry = job.summary_retry
  const error = job.error
    ? systemText(
        job.error.replace(
          "Provider request timed out; it was not automatically retried",
          "Provider request timed out"
        )
      )
    : null
  if (
    ["pending_summary", "failed"].includes(job.status) &&
    retry?.mail_reload_id
  ) {
    return {
      label: t("正在重新读取原文"),
      description: t("正在读取原文；成功后将在当前记录上重新整理。"),
      waitingLabel: t("正在重新读取原文"),
      error: null,
      stopped: false,
      running: true,
      canRetry: false,
    }
  }
  if (job.status === "pending_summary" && retry?.attempt_id) {
    return {
      label: t(
        job.content?.stage === "classifying"
          ? "正在检查邮件类型"
          : job.content?.stage === "compressing"
            ? "正在精简播报"
            : "正在整理"
      ),
      description:
        job.content?.stage === "classifying"
          ? t("正在核实邮件用途；确认是推广邮件后会过滤播报，原文仍保留。")
          : job.content?.stage === "compressing"
            ? t(
                "正在精简播报，保留金额、期限、否定与条件；不会重新读取或翻译全文。"
              )
            : job.content?.stage === "extracting"
              ? t(
                  "正在理解正文，等待内容服务返回（含排队与模型处理）；已缓存 {0} 个成功步骤。当前理解阶段已用时约 {1} 秒（单次服务请求上限 60 秒）。",
                  [
                    job.content.completed_steps,
                    Math.max(
                      0,
                      Math.floor(
                        (Date.now() -
                          (job.content.stage_started_at ??
                            retry.started_at ??
                            Date.now())) /
                          1000
                      )
                    ),
                  ]
                )
              : job.content?.stage === "merging"
                ? t("正在合并已提取的事实，等待模型返回；已完成的片段已缓存。")
                : t("AI 正在整理（第 {0}/{1} 次尝试）", [retry.attempts, 3]),
      waitingLabel: t("AI 正在整理消息"),
      error: null,
      stopped: false,
      running: true,
      canRetry: false,
    }
  }
  if (job.status === "pending_summary" && job.error) {
    const scheduled = job.wait_reason === "summary_retry_scheduled"
    return {
      label: t(scheduled ? "等待重试" : "整理未完成"),
      description: scheduled
        ? t("等待自动重试（计划时间：{0}，最多 {1} 次尝试）。", [
            fullTime(job.ready_at),
            3,
          ])
        : t("整理未完成，消息已保留。可手动重试。"),
      waitingLabel: t(scheduled ? "等待自动重试" : "可手动重试"),
      error,
      stopped: false,
      running: false,
      // Waiting backoff is safe to retry explicitly; active attempts were handled above.
      canRetry: true,
    }
  }
  if (job.status === "failed" && retry?.failure_kind) {
    const exhausted = job.wait_reason === "summary_retry_exhausted"
    if (retry.failure_kind === "mail_read")
      return {
        label: t("原文重读失败"),
        description: t("原文重读失败，未发起新的 AI 请求。原始消息已保留。"),
        waitingLabel: t("可重试读取原文"),
        error: systemText(retry.mail_reload_error || job.error),
        stopped: true,
        running: false,
        canRetry: true,
      }
    return {
      label: t("整理失败"),
      description: exhausted
        ? t("已尝试 {0} 次，自动重试已停止。原始消息已保留，请手动重试。", [
            retry.attempts,
          ])
        : ["authentication", "configuration"].includes(retry.failure_kind)
          ? t("自动整理已停止，请检查 AI 摘要设置后重试。")
          : t(
              "内容整理未完成，已保留原文与成功步骤。请重试整理；无需因内容过长修改 AI 配置。"
            ),
      waitingLabel: t("可手动重试"),
      error,
      stopped: true,
      running: false,
      canRetry: true,
    }
  }
  return null
}
