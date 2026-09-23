import { expect, it } from "vitest"
import { sampleGreeting } from "./presentation"
it("uses the saved salutation without hardcoded personal names", () => {
  expect(sampleGreeting("先生")).toMatch(/^晚上好，先生。/)
  expect(sampleGreeting("  女士  ")).toMatch(/^晚上好，女士。/)
})
it("omits the salutation and comma when empty", () => {
  expect(sampleGreeting("")).toMatch(/^晚上好。我是 ORIS。/)
  expect(sampleGreeting("  ")).toBe(sampleGreeting(""))
})
