// Filter eligible batch actions and collect per-message failures without hiding partial results.
import type { Job, JobAction } from "./api"

export type BatchAction = Extract<
  JobAction,
  "handled" | "skip" | "archive" | "restore" | "delete"
>
const terminal = new Set(["completed", "cancelled", "skipped", "expired"])
export function canBatch(job: Job, action: BatchAction): boolean {
  if (job.deleted) return false
  if (action === "handled") return !job.handled
  if (action === "skip") return !job.handled && !terminal.has(job.status)
  const historical =
    terminal.has(job.status) ||
    job.handled ||
    ["failed", "interrupted"].includes(job.status)
  if (!historical) return false
  return action === "archive"
    ? !job.archived
    : action === "restore"
      ? Boolean(job.archived)
      : true
}

// Use the same per-record command as single actions; report every outcome.
export async function executeBatch(
  ids: string[],
  action: BatchAction,
  apply: (id: string, action: BatchAction) => Promise<unknown>
) {
  const succeeded: string[] = []
  const failed: { id: string; error: string }[] = []
  for (const id of new Set(ids)) {
    try {
      await apply(id, action)
      succeeded.push(id)
    } catch (error) {
      failed.push({
        id,
        error: error instanceof Error ? error.message : String(error),
      })
    }
  }
  return { succeeded, failed }
}
