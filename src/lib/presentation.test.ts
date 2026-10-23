import { expect, it } from "vitest"
import { errorText, sampleGreeting } from "./presentation"
it("uses the saved salutation without hardcoded personal names", () => {
  expect(sampleGreeting("先生")).toMatch(/^晚上好，先生。/)
  expect(sampleGreeting("  女士  ")).toMatch(/^晚上好，女士。/)
})
it("omits the salutation and comma when empty", () => {
  expect(sampleGreeting("")).toMatch(/^晚上好。我是 ORIS。/)
  expect(sampleGreeting("  ")).toBe(sampleGreeting(""))
})

it("explains stale configuration and unknown outcomes without exposing control codes", () => {
  expect(errorText("configuration_conflict: Settings changed")).toContain(
    "当前草稿仍保留"
  )
  expect(errorText(new Error("outcome_unknown: interrupted"))).toContain(
    "勿直接重复执行"
  )
  expect(errorText("Fixture provider error")).toBe("Fixture provider error")
})
