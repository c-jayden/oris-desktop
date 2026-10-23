import { describe, expect, it, vi } from "vitest"
import { canBatch, executeBatch } from "./batch-jobs"
import type { Job } from "./api"

describe("batch record actions", () => {
  it("deduplicates IDs, continues after failure and reports every outcome", async () => {
    const apply = vi.fn(async (id: string) => {
      if (id === "failed") throw new Error("record is playing")
    })
    const result = await executeBatch(
      ["summary", "failed", "summary", "last"],
      "archive",
      apply
    )
    expect(result).toEqual({
      succeeded: ["summary", "last"],
      failed: [{ id: "failed", error: "record is playing" }],
    })
    expect(apply).toHaveBeenCalledTimes(3)
  })
  it("allows handling or skipping playing items but never archives active audio", () => {
    const job = { status: "playing", handled: false } as Job
    expect(canBatch(job, "handled")).toBe(true)
    expect(canBatch(job, "skip")).toBe(true)
    expect(canBatch(job, "archive")).toBe(false)
    expect(
      canBatch({ ...job, handled: true, status: "interrupted" }, "handled")
    ).toBe(false)
    expect(
      canBatch({ ...job, archived: true, status: "completed" }, "restore")
    ).toBe(true)
  })
})
