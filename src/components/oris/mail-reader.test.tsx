// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { MailReader } from "./mail-reader"
import type { EventRecord, Job } from "@/lib/api"
let job: Job
const event = {
  id: "e",
  source_kind: "mail",
  source: "Source A",
  body: "Please review the original notice.",
  title: "Original title",
} as EventRecord
const retry = vi.fn()
const props = () => ({
  job,
  event,
  originalText: event.body,
  title: event.title,
  sender: "Team",
  language: "zh",
  multiple: false,
  missing: false,
  actions: null,
  retryTranslation: retry,
  retrying: false,
})
beforeEach(() => {
  retry.mockClear()
  job = {
    id: "j",
    content: {
      translation_state: "running",
      translation_done: 0,
      translation_total: 1,
    },
  } as Job
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    }
  )
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})
it("uses a spinner without a one-part fraction and switches tabs without requesting content", () => {
  const { rerender } = render(<MailReader {...props()} />)
  expect(screen.getByRole("tab", { name: "译文" })).toHaveAttribute(
    "aria-description",
    "正在翻译正文"
  )
  expect(screen.queryByText(/0\/1|1\/1/)).toBeNull()
  fireEvent.mouseDown(screen.getByRole("tab", { name: "原文" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(screen.getByRole("tabpanel", { name: "原文" })).toBeVisible()
  expect(retry).not.toHaveBeenCalled()
  job = {
    ...job,
    content: { ...job.content!, translation_done: 1, translation_total: 3 },
  }
  rerender(<MailReader {...props()} />)
  expect(screen.getByRole("tab", { name: "译文" })).toHaveAttribute(
    "aria-description",
    expect.stringContaining("1/3")
  )
})
it("keeps failed translation recovery in its panel and removes completed indicators", () => {
  job = {
    ...job,
    content: {
      ...job.content!,
      translation_state: "failed",
      translation_error: "服务请求超时",
    },
  }
  const { rerender } = render(<MailReader {...props()} />)
  fireEvent.click(screen.getByRole("button", { name: "重试翻译" }))
  expect(retry).toHaveBeenCalledTimes(1)
  job = { ...job, content: { ...job.content!, translation_state: "completed" } }
  rerender(
    <MailReader
      {...props()}
      presentation={{
        event_id: "e",
        title: "标题",
        sender: "团队",
        body: "译文已经就绪。",
      }}
    />
  )
  expect(document.querySelector(".translation-indicator")).toBeNull()
  expect(screen.queryByText("简报已就绪。")).toBeNull()
})
it("omits unnecessary same-language tabs and keeps sources separate", () => {
  render(
    <>
      <MailReader
        {...props()}
        originalText="这是一段完整的中文正文，请核对说明和条件。"
      />
      <MailReader
        {...props()}
        event={{ ...event, id: "second", source: "Source B" }}
        originalText="Please read the other English source."
        title="Source B title"
        multiple
      />
    </>
  )
  expect(screen.getAllByRole("tab", { name: "译文" })).toHaveLength(1)
  expect(screen.getByText("Source B title")).toBeVisible()
  expect(screen.getByText(/完整的中文正文/)).toBeVisible()
})
it("keeps the selected tab state independent of its progress tooltip", () => {
  render(<MailReader {...props()} />)
  const tab = screen.getByRole("tab", { name: "译文" })
  expect(tab).toHaveAttribute("data-state", "active")
  fireEvent.focus(tab)
  expect(tab).toHaveAttribute("data-state", "active")
  fireEvent.blur(tab)
  expect(tab).toHaveAttribute("data-state", "active")
})
it("switches content without active scroll or anchor restoration", () => {
  const scroll = vi.fn()
  HTMLElement.prototype.scrollIntoView = scroll
  const rect = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      return {
        top: this.classList.contains("mail-reader") ? -200 : 0,
        height: 100,
        bottom: 100,
      } as DOMRect
    })
  render(
    <article className="message-detail">
      <MailReader {...props()} />
    </article>
  )
  fireEvent.mouseDown(screen.getByRole("tab", { name: "原文" }), {
    button: 0,
    ctrlKey: false,
  })
  fireEvent.mouseDown(screen.getByRole("tab", { name: "译文" }), {
    button: 0,
    ctrlKey: false,
  })
  expect(scroll).not.toHaveBeenCalled()
  rect.mockRestore()
})
