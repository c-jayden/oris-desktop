import { expect, it } from "vitest"
import { httpSpeechExample } from "./http-examples"

it("copies a retryable request with real line breaks and a caller-supplied ID", () => {
  const example = httpSpeechExample(
    "http://127.0.0.1:17653",
    "fixture-token",
    "operation-one"
  )
  expect(example.split("\n")).toHaveLength(5)
  expect(
    example
      .split("\n")
      .slice(0, 4)
      .every((line) => line.endsWith(" \\"))
  ).toBe(true)
  expect(example).toContain("Idempotency-Key: operation-one")
  expect(example).not.toContain("deploy-001")
  expect(
    httpSpeechExample(
      "http://127.0.0.1:17653",
      "fixture-token",
      "operation-one"
    )
  ).toBe(example)
  expect(
    httpSpeechExample(
      "http://127.0.0.1:17653",
      "fixture-token",
      "operation-two"
    )
  ).not.toBe(example)
})

it("quotes credentials as literal shell data", () => {
  const example = httpSpeechExample(
    "http://127.0.0.1:17653",
    "fixture'$(not-a-command)",
    "id"
  )
  expect(example).toContain(
    "'Authorization: Bearer fixture'\\''$(not-a-command)'"
  )
})
