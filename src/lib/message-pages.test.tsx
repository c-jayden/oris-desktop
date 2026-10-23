// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react"
import { afterEach, beforeEach, expect, it, vi } from "vitest"
import { api, type MessagePage, type MessageQuery } from "./api"
import { useMessagePages } from "./message-pages"

vi.mock("./api", () => ({ api: { messages: vi.fn() } }))
beforeEach(() => vi.mocked(api.messages).mockReset())
afterEach(cleanup)
const empty: MessagePage = { items: [], next: null }

it("separates initial loading from an empty-result refresh and clears it on lock", async () => {
  vi.mocked(api.messages).mockResolvedValue(empty)
  const { result, rerender } = renderHook(
    ({ enabled, version }) =>
      useMessagePages({ view: "pending" }, enabled, version),
    { initialProps: { enabled: true, version: 0 } }
  )
  expect(result.current.loading).toBe(true)
  await waitFor(() => expect(result.current.loading).toBe(false))
  let finish!: (page: MessagePage) => void
  vi.mocked(api.messages).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  rerender({ enabled: true, version: 1 })
  await waitFor(() => expect(result.current.busy).toBe(true))
  expect(result.current.loading).toBe(false)
  rerender({ enabled: false, version: 1 })
  await act(async () => finish(empty))
  expect(result.current.items).toEqual([])
  expect(result.current.busy).toBe(false)
  expect(result.current.loading).toBe(false)
  rerender({ enabled: true, version: 1 })
  await waitFor(() => expect(api.messages).toHaveBeenCalledTimes(3))
})

it("does not reuse an old filter's error or a late reply", async () => {
  vi.mocked(api.messages).mockRejectedValueOnce(new Error("Old filter failed"))
  const { result, rerender } = renderHook(
    ({ view }: { view: MessageQuery["view"] }) =>
      useMessagePages({ view }, true, 0),
    { initialProps: { view: "pending" as MessageQuery["view"] } }
  )
  await waitFor(() => expect(result.current.error).toBe("Old filter failed"))
  let finish!: (page: MessagePage) => void
  vi.mocked(api.messages).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  rerender({ view: "history" })
  expect(result.current.error).toBe("")
  expect(result.current.loading).toBe(true)
  await waitFor(() => expect(finish).toBeDefined())
  vi.mocked(api.messages).mockResolvedValue(empty)
  rerender({ view: "all" })
  await waitFor(() => expect(result.current.loading).toBe(false))
  await act(async () => finish({ items: [], next: [1, "obsolete"] }))
  expect(result.current.next).toBeNull()
})

it("uses the continuation cursor and ignores late unmounted requests", async () => {
  vi.mocked(api.messages).mockResolvedValue({ items: [], next: [1, "next"] })
  const { result, unmount } = renderHook(() =>
    useMessagePages({ view: "all" }, true, 0)
  )
  await waitFor(() => expect(result.current.loading).toBe(false))
  await act(() => result.current.loadMore())
  expect(api.messages).toHaveBeenLastCalledWith(
    expect.objectContaining({ before: [1, "next"] })
  )
  let finish!: (page: MessagePage) => void
  vi.mocked(api.messages).mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve
      })
  )
  let pending!: Promise<void>
  act(() => {
    pending = result.current.reload()
  })
  unmount()
  await act(async () => {
    finish(empty)
    await pending
  })
  expect(api.messages).toHaveBeenCalledTimes(3)
})
