// Show frames from the native camera session also used for identity checks.
import { useCallback, useEffect, useRef, useState } from "react"
import { Camera, RefreshCw, Square } from "lucide-react"
import { api, type CameraDevice, type CameraPreview } from "@/lib/api"
import { errorText } from "@/lib/presentation"
import { Button } from "@/components/ui/button"
import { BusyButton, ChoiceField } from "@/components/oris/form-controls"

export function CameraPanel({
  deviceId,
  authorized,
  busy,
  onDeviceChange,
}: {
  deviceId: string
  authorized: boolean
  busy: boolean
  onDeviceChange: (id: string) => Promise<boolean>
}) {
  const [devices, setDevices] = useState<CameraDevice[]>([])
  const [loading, setLoading] = useState(false)
  const [starting, setStarting] = useState(false)
  const [changing, setChanging] = useState(false)
  const [preview, setPreview] = useState<CameraPreview | null>(null)
  const [image, setImage] = useState<string | null>(null)
  const [error, setError] = useState<string | null>(null)
  const generation = useRef(0)
  const session = useRef<string | null>(null)
  const mounted = useRef(false)
  const listRequest = useRef(0)

  const loadDevices = useCallback(async () => {
    const request = ++listRequest.current
    setLoading(true)
    try {
      const result = await api.cameraDevices()
      if (mounted.current && request === listRequest.current) {
        setDevices(result)
        setError(result.length ? null : "未发现摄像头，请连接设备后刷新。")
      }
    } catch (failure) {
      if (mounted.current && request === listRequest.current)
        setError(errorText(failure))
    } finally {
      if (mounted.current && request === listRequest.current) setLoading(false)
    }
  }, [])

  const stop = useCallback(async () => {
    generation.current += 1
    const id = session.current
    session.current = null
    if (mounted.current) {
      setPreview(null)
      setImage(null)
      setStarting(false)
    }
    if (id) await api.stopCamera(id).catch(() => {})
  }, [])

  useEffect(() => {
    mounted.current = true
    let active = true
    queueMicrotask(() => {
      if (active) void loadDevices()
    })
    const hidden = () => {
      if (document.visibilityState === "hidden") void stop()
    }
    document.addEventListener("visibilitychange", hidden)
    return () => {
      active = false
      mounted.current = false
      listRequest.current += 1
      document.removeEventListener("visibilitychange", hidden)
      void stop()
    }
  }, [loadDevices, stop])

  useEffect(() => {
    if (!preview) return
    let active = true
    let timer: ReturnType<typeof setTimeout> | undefined
    let sequence = 0
    let lastFrame = Date.now()
    const id = preview.session_id
    const tick = async () => {
      try {
        const frame = await api.cameraFrame(id)
        if (!active || session.current !== id) return
        if (!frame.active || frame.error)
          throw new Error(frame.error || "摄像头预览已停止")
        if (frame.image && frame.sequence !== sequence) {
          if (!/^data:image\/(?:jpeg|png);base64,/.test(frame.image))
            throw new Error("摄像头返回了无效画面")
          sequence = frame.sequence
          lastFrame = Date.now()
          setImage(frame.image)
        } else if (Date.now() - lastFrame > 5000) {
          throw new Error("未收到新的摄像头画面，请检查设备是否被占用或断开。")
        }
        // Poll only one frame at a time. This also keeps the native preview lease alive.
        timer = setTimeout(() => {
          void tick()
        }, 250)
      } catch (failure) {
        if (!active || session.current !== id) return
        setError(errorText(failure))
        void stop()
      }
    }
    void tick()
    return () => {
      active = false
      clearTimeout(timer)
    }
  }, [preview, stop])

  const start = async () => {
    if (starting || session.current) return
    const current = ++generation.current
    setStarting(true)
    setError(null)
    setImage(null)
    try {
      const result = await api.startCamera()
      // A late start must not turn the camera back on after leaving this page.
      if (!mounted.current || current !== generation.current) {
        await api.stopCamera(result.session_id)
        return
      }
      session.current = result.session_id
      setPreview(result)
    } catch (failure) {
      if (mounted.current && current === generation.current)
        setError(errorText(failure))
    } finally {
      if (mounted.current && current === generation.current) setStarting(false)
    }
  }
  const changeDevice = async (id: string) => {
    setChanging(true)
    try {
      await stop()
      await onDeviceChange(id)
    } finally {
      if (mounted.current) setChanging(false)
    }
  }
  const options = [
    { value: "default", label: "跟随系统默认摄像头" },
    ...devices.map((device) => ({
      value: device.id,
      label: device.name + (device.is_default ? "（系统默认）" : ""),
    })),
  ]
  if (!options.some((option) => option.value === deviceId))
    options.push({ value: deviceId, label: "已选摄像头（当前未连接）" })

  return (
    <div className="camera-panel">
      <div className="camera-preview" aria-label="摄像头实时预览">
        {image ? (
          <img src={image} alt="当前摄像头实时画面" draggable={false} />
        ) : (
          <div className="camera-preview-empty">
            <Camera aria-hidden="true" />
            <span>
              {starting || preview
                ? "正在等待摄像头画面…"
                : "点击「测试摄像头」查看画面"}
            </span>
          </div>
        )}
        {image && (
          <span className="camera-preview-live">实时预览 · 仅本机</span>
        )}
      </div>
      <div className="camera-panel-controls">
        <ChoiceField
          label="摄像头设备"
          value={deviceId}
          options={options}
          onChange={(id) => {
            void changeDevice(id)
          }}
          disabled={busy || starting || changing}
          description={
            preview
              ? `正在使用：${preview.device_name}`
              : "预览与身份核验使用同一设备"
          }
        />
        <div className="flex flex-wrap gap-2">
          {preview ? (
            <Button
              variant="outline"
              onClick={() => {
                void stop()
              }}
            >
              <Square data-icon="inline-start" />
              停止预览
            </Button>
          ) : (
            <BusyButton
              busy={starting}
              disabled={!authorized || busy || changing || !devices.length}
              onClick={() => {
                void start()
              }}
            >
              <Camera data-icon="inline-start" />
              测试摄像头
            </BusyButton>
          )}
          <BusyButton
            variant="outline"
            busy={loading}
            onClick={() => {
              void loadDevices()
            }}
          >
            <RefreshCw data-icon="inline-start" />
            刷新设备
          </BusyButton>
        </div>
        <p className="form-hint">
          确认画面清晰、只有你一人，再录入身份。离开页面或锁屏时预览会关闭，画面不会保存。
        </p>
        {error && (
          <p className="camera-error" role="alert">
            {error}
          </p>
        )}
      </div>
    </div>
  )
}
