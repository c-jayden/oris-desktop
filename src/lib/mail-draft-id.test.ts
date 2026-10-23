import { afterEach, expect, it, vi } from "vitest"
import { mailDraftId } from "./mail-draft-id"
afterEach(() => vi.unstubAllGlobals())
it("creates a valid draft UUID without requiring the secure-context randomUUID method", () => {
  vi.stubGlobal("crypto", {
    getRandomValues: (bytes: Uint8Array) => {
      bytes.set(Array.from({ length: 16 }, (_, i) => i))
      return bytes
    },
  })
  expect(mailDraftId()).toBe("00010203-0405-4607-8809-0a0b0c0d0e0f")
})
