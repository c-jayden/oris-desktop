import { expect, it } from "vitest"
import { previewSnapshot } from "./api"
import { summaryReadiness } from "./summary-readiness"
it("requires a valid service, model and available credential", () => {
  const snapshot = {
    ...previewSnapshot,
    settings: {
      ...previewSnapshot.settings,
      summary: { base_url: "", model: "" },
    },
    secret_status: { ...previewSnapshot.secret_status, summary: false },
  }
  expect(summaryReadiness(snapshot).missing).toEqual([
    "service",
    "model",
    "key",
  ])
  snapshot.settings.summary = {
    base_url: "https://fixture.example.test/v1",
    model: "fixture",
  }
  expect(summaryReadiness(snapshot).missing).toEqual(["key"])
  snapshot.secret_status.summary = true
  expect(summaryReadiness(snapshot).ready).toBe(true)
  expect(
    summaryReadiness({
      ...snapshot,
      summary_readiness: { ready: false, missing: ["key"] },
    }).ready
  ).toBe(false)
})
