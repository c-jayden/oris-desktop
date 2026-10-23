import { expect, it } from "vitest"
import {
  pronunciationEntries,
  pronunciationValues,
} from "./pronunciation-entries"
it("round-trips saved dictionary entries including slashes in pronunciations", () => {
  const saved = ["ORIS/Oris", "  word  / read / out ", "中文/zhong1 wen2"]
  expect(pronunciationValues(pronunciationEntries(saved))).toEqual(saved)
  expect(pronunciationValues([])).toEqual([])
})
it("rejects incomplete, ambiguous, oversized and control-containing entries", () => {
  for (const entry of [
    { id: 0, word: "", pronunciation: "x" },
    { id: 0, word: "a/b", pronunciation: "c" },
    { id: 0, word: "a", pronunciation: "x\ny" },
    { id: 0, word: "中".repeat(200), pronunciation: "x" },
  ])
    expect(() => pronunciationValues([entry])).toThrow()
  expect(() =>
    pronunciationValues(
      Array.from({ length: 101 }, (_, id) => ({
        id,
        word: "a",
        pronunciation: "b",
      }))
    )
  ).toThrow("100")
})
