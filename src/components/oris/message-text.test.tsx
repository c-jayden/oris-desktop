// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest"
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { MessageText } from "./message-text"
import { api } from "@/lib/api"
vi.mock("@/lib/api", () => ({
  api: { openExternalLink: vi.fn().mockResolvedValue(undefined) },
}))
afterEach(() => {
  cleanup()
  vi.clearAllMocks()
})
it("renders only safe text links and opens the exact destination externally", async () => {
  render(
    <MessageText
      text={
        "Visit [解决方案提供商平台](<https://example.test/Portal?a=1&b=2>). <script>bad()</script> javascript:bad()"
      }
    />
  )
  const link = screen.getByRole("link", { name: "解决方案提供商平台" })
  expect(link).toHaveAttribute("href", "https://example.test/Portal?a=1&b=2")
  expect(link).toHaveAttribute("rel", "noopener noreferrer")
  expect(document.querySelector("script")).toBeNull()
  fireEvent.click(link)
  await waitFor(() =>
    expect(api.openExternalLink).toHaveBeenCalledWith(
      "https://example.test/Portal?a=1&b=2"
    )
  )
  expect(screen.getAllByRole("link")).toHaveLength(1)
})
it("keeps URL punctuation outside links and reports open failures", async () => {
  vi.mocked(api.openExternalLink).mockRejectedValueOnce(
    new Error("Browser unavailable")
  )
  render(
    <MessageText text="See HTTPS://example.test/a. Contact mailto:support@example.test" />
  )
  expect(
    screen.getByRole("link", { name: "HTTPS://example.test/a" })
  ).toHaveAttribute("href", "HTTPS://example.test/a")
  fireEvent.click(
    screen.getByRole("link", { name: "mailto:support@example.test" })
  )
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Browser unavailable"
  )
})
it("uses a real host for opaque links, retains named anchors and copies the exact URL without visiting", async () => {
  const url = "https://track.example.test/click?token=" + "a".repeat(120)
  const copy = vi.fn().mockResolvedValue(undefined)
  vi.stubGlobal("navigator", { clipboard: { writeText: copy } })
  render(<MessageText text={`${url}\n[App Store](<${url}>)`} compactLinks />)
  expect(
    screen.getByRole("link", { name: "track.example.test" })
  ).toHaveAttribute("href", url)
  expect(screen.getByRole("link", { name: "App Store" })).toHaveAttribute(
    "href",
    url
  )
  expect(api.openExternalLink).not.toHaveBeenCalled()
  fireEvent.click(screen.getByLabelText("查看链接地址：App Store"))
  fireEvent.click(screen.getAllByText("复制链接")[1])
  await waitFor(() => expect(copy).toHaveBeenCalledWith(url))
  expect(api.openExternalLink).not.toHaveBeenCalled()
  vi.unstubAllGlobals()
})
