// @vitest-environment jsdom
// Use fake camera replies to check cleanup without accessing real hardware.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react"
import "@testing-library/jest-dom/vitest"
import { api, type CameraPreview } from "@/lib/api"
import { CameraPanel } from "./camera-panel"

vi.mock("@/lib/api", () => ({
  api: {
    cameraDevices: vi.fn(),
    startCamera: vi.fn(),
    cameraFrame: vi.fn(),
    stopCamera: vi.fn(),
  },
}))
const session: CameraPreview = {
  session_id: "preview-one",
  device_id: "usb-one",
  device_name: "Test USB Camera",
}
const mount = () =>
  render(
    <CameraPanel
      deviceId="default"
      authorized
      busy={false}
      onDeviceChange={vi.fn().mockResolvedValue(true)}
    />
  )
beforeEach(() => {
  vi.clearAllMocks()
  vi.mocked(api.cameraDevices).mockResolvedValue([
    { id: "usb-one", name: "Test USB Camera", is_default: true },
  ])
  vi.mocked(api.startCamera).mockResolvedValue(session)
  vi.mocked(api.stopCamera).mockResolvedValue(undefined)
  vi.mocked(api.cameraFrame).mockResolvedValue({
    active: true,
    image: "data:image/jpeg;base64,AAAA",
    sequence: 1,
    error: null,
  })
})
afterEach(() => cleanup())

describe("native camera preview lifecycle", () => {
  it("accepts PNG preview frames from the Windows camera worker", async () => {
    vi.mocked(api.cameraFrame).mockResolvedValue({
      active: true,
      image: "data:image/png;base64,AAAA",
      sequence: 1,
      error: null,
    })
    mount()
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "测试摄像头" })).toBeEnabled()
    )
    fireEvent.click(screen.getByRole("button", { name: "测试摄像头" }))
    expect(await screen.findByAltText("当前摄像头实时画面")).toHaveAttribute(
      "src",
      "data:image/png;base64,AAAA"
    )
  })
  it("starts only after a click and closes its own session on unmount", async () => {
    const view = mount()
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "测试摄像头" })).toBeEnabled()
    )
    expect(api.startCamera).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole("button", { name: "测试摄像头" }))
    expect(await screen.findByAltText("当前摄像头实时画面")).toBeInTheDocument()
    view.unmount()
    await waitFor(() =>
      expect(api.stopCamera).toHaveBeenCalledWith("preview-one")
    )
  })
  it("closes a delayed start reply after the user has left the page", async () => {
    let finish!: (value: CameraPreview) => void
    vi.mocked(api.startCamera).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          finish = resolve
        })
    )
    const view = mount()
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "测试摄像头" })).toBeEnabled()
    )
    fireEvent.click(screen.getByRole("button", { name: "测试摄像头" }))
    view.unmount()
    await act(async () => {
      finish(session)
    })
    expect(api.stopCamera).toHaveBeenCalledWith("preview-one")
    expect(api.cameraFrame).not.toHaveBeenCalled()
  })
  it("clears the preview and shows a device failure instead of leaving a frozen image", async () => {
    vi.mocked(api.cameraFrame).mockResolvedValue({
      active: false,
      image: null,
      sequence: 0,
      error: "所选摄像头已断开",
    })
    mount()
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "测试摄像头" })).toBeEnabled()
    )
    fireEvent.click(screen.getByRole("button", { name: "测试摄像头" }))
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "所选摄像头已断开"
    )
    expect(screen.queryByAltText("当前摄像头实时画面")).not.toBeInTheDocument()
    expect(api.stopCamera).toHaveBeenCalledWith("preview-one")
  })
})
