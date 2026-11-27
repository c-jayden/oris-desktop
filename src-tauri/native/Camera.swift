import AVFoundation
// One camera session serves both the preview and fresh identity samples.
import AppKit
import CoreImage
import CoreMedia
import CoreVideo

private func cameraJSON(_ value: Any) -> UnsafeMutablePointer<CChar>? {
  guard let data = try? JSONSerialization.data(withJSONObject: value),
    let text = String(data: data, encoding: .utf8)
  else { return nil }
  return strdup(text)
}

private struct CameraImage {
  let bytes: Data
  let width: Int
  let height: Int
  let sequence: Int
  let capturedAt: Double
}

// The frame callback keeps a small in-memory ring. No images are written to disk.
private final class CameraFrames: NSObject, AVCaptureVideoDataOutputSampleBufferDelegate {
  private let condition = NSCondition()
  private var images: [CameraImage] = []
  private var sequence = 0
  private var cancelled = false
  private var seen = 0
  private var firstFrameAt: Double?
  private var lastFrame = 0.0

  func cancel() {
    condition.lock()
    cancelled = true
    images.removeAll()
    condition.broadcast()
    condition.unlock()
  }
  func latest() -> CameraImage? {
    condition.lock()
    defer { condition.unlock() }
    return cancelled ? nil : images.last
  }
  func freshBurst() -> [CameraImage]? {
    condition.lock()
    defer { condition.unlock() }
    let after = sequence
    let end = ProcessInfo.processInfo.systemUptime + 6
    while !cancelled && !orisCameraSessionBlocked() && ProcessInfo.processInfo.systemUptime < end {
      let fresh = images.filter { $0.sequence > after }
      if fresh.count == 8 { return fresh }
      _ = condition.wait(
        until: Date().addingTimeInterval(
          min(0.1, max(0, end - ProcessInfo.processInfo.systemUptime))))
    }
    let fresh = images.filter { $0.sequence > after }
    return !cancelled && !orisCameraSessionBlocked() && fresh.count >= 3 ? fresh : nil
  }
  func captureOutput(
    _ output: AVCaptureOutput, didOutput sampleBuffer: CMSampleBuffer,
    from connection: AVCaptureConnection
  ) {
    if orisCameraSessionBlocked() {
      cancel()
      return
    }
    seen += 1
    let now = ProcessInfo.processInfo.systemUptime
    if firstFrameAt == nil { firstFrameAt = now }
    guard now - (firstFrameAt ?? now) >= 0.7, now - lastFrame >= 0.18,
      let buffer = CMSampleBufferGetImageBuffer(sampleBuffer)
    else { return }
    lastFrame = now
    CVPixelBufferLockBaseAddress(buffer, .readOnly)
    defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
    let width = CVPixelBufferGetWidth(buffer)
    let height = CVPixelBufferGetHeight(buffer)
    guard width > 0, height > 0, width <= 1920, height <= 1920,
      let base = CVPixelBufferGetBaseAddress(buffer)
    else { return }
    let stride = CVPixelBufferGetBytesPerRow(buffer)
    guard stride >= width * 4 else { return }
    var bytes = Data(count: width * height * 4)
    bytes.withUnsafeMutableBytes { storage in
      guard let target = storage.baseAddress else { return }
      for y in 0..<height {
        memcpy(target.advanced(by: y * width * 4), base.advanced(by: y * stride), width * 4)
      }
    }
    condition.lock()
    defer { condition.unlock() }
    guard !cancelled else { return }
    sequence += 1
    images.append(
      CameraImage(bytes: bytes, width: width, height: height, sequence: sequence, capturedAt: now))
    if images.count > 8 { images.removeFirst(images.count - 8) }
    condition.broadcast()
  }
}

final class OrisCamera {
  static let shared = OrisCamera()
  private let lifecycle = DispatchQueue(label: "com.jaydenh.oris.camera.session")
  private let state = NSLock()
  private let frameQueue = DispatchQueue(label: "com.jaydenh.oris.camera.frames")
  private let imageContext = CIContext(options: [.cacheIntermediates: false])
  private var session: AVCaptureSession?
  private var output: AVCaptureVideoDataOutput?
  private var frames: CameraFrames?
  private var activeBurstFrames: CameraFrames?
  private var currentDevice: AVCaptureDevice?
  private var previewToken: String?
  private var previewFrames: CameraFrames?
  private var heartbeat = 0.0
  private var watchdog: DispatchSourceTimer?

  private init() {
    let timer = DispatchSource.makeTimerSource(queue: lifecycle)
    timer.schedule(deadline: .now() + 1, repeating: 1)
    timer.setEventHandler { [weak self] in
      guard let self = self else { return }
      self.state.lock()
      let expired =
        self.previewToken != nil && ProcessInfo.processInfo.systemUptime - self.heartbeat > 3
      self.state.unlock()
      if expired {
        self.clearPreview()
        self.stopSession()
      }
    }
    timer.resume()
    watchdog = timer
  }
  static func devices() -> [AVCaptureDevice] {
    AVCaptureDevice.DiscoverySession(
      deviceTypes: [.builtInWideAngleCamera, .external, .continuityCamera],
      mediaType: .video, position: .unspecified
    ).devices
  }
  var previewActive: Bool {
    state.lock()
    defer { state.unlock() }
    return previewToken != nil
  }
  private func clearPreview() {
    state.lock()
    previewToken = nil
    previewFrames = nil
    state.unlock()
  }
  func stopAll() {
    state.lock()
    let previous = previewFrames
    let burst = activeBurstFrames
    previewToken = nil
    previewFrames = nil
    state.unlock()
    previous?.cancel()
    burst?.cancel()
    lifecycle.async { self.stopSession() }
  }
  private func stopSession() {
    clearPreview()
    frames?.cancel()
    session?.stopRunning()
    output?.setSampleBufferDelegate(nil, queue: nil)
    frameQueue.sync {}
    frames = nil
    output = nil
    session = nil
    currentDevice = nil
  }
  private func startSession(_ id: String) -> Int32 {
    guard !orisCameraSessionBlocked() else { return -8 }
    guard AVCaptureDevice.authorizationStatus(for: .video) == .authorized else { return -1 }
    if let session = session, session.isRunning,
      (id == "default" && currentDevice?.uniqueID == AVCaptureDevice.default(for: .video)?.uniqueID)
        || id == currentDevice?.uniqueID
    {
      return 0
    }
    stopSession()
    let device =
      id == "default"
      ? AVCaptureDevice.default(for: .video) : Self.devices().first { $0.uniqueID == id }
    guard let device = device else { return id == "default" ? -3 : -9 }
    guard !device.isInUseByAnotherApplication else { return -2 }
    do {
      let session = AVCaptureSession()
      guard session.canSetSessionPreset(.vga640x480) else { return -4 }
      session.sessionPreset = .vga640x480
      let input = try AVCaptureDeviceInput(device: device)
      let output = AVCaptureVideoDataOutput()
      output.videoSettings = [kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA]
      output.alwaysDiscardsLateVideoFrames = true
      let frames = CameraFrames()
      output.setSampleBufferDelegate(frames, queue: frameQueue)
      guard session.canAddInput(input), session.canAddOutput(output) else { return -4 }
      session.addInput(input)
      session.addOutput(output)
      self.session = session
      self.output = output
      self.frames = frames
      currentDevice = device
      session.startRunning()
      guard session.isRunning, !orisCameraSessionBlocked() else {
        stopSession()
        return -8
      }
      return 0
    } catch {
      stopSession()
      return -4
    }
  }
  func startPreview(_ id: String) -> [String: Any] {
    lifecycle.sync {
      clearPreview()
      let status = startSession(id)
      guard status == 0, let frames = frames, let device = currentDevice else {
        return ["status": status]
      }
      let token = UUID().uuidString
      state.lock()
      previewToken = token
      previewFrames = frames
      heartbeat = ProcessInfo.processInfo.systemUptime
      state.unlock()
      return [
        "status": 0, "session_id": token, "device_id": device.uniqueID,
        "device_name": device.localizedName,
      ]
    }
  }
  func stopPreview(_ token: String) {
    lifecycle.sync {
      state.lock()
      let matches = previewToken == token
      state.unlock()
      if matches {
        clearPreview()
        stopSession()
      }
    }
  }
  func previewFrame(_ token: String) -> [String: Any] {
    guard !orisCameraSessionBlocked(),
      AVCaptureDevice.authorizationStatus(for: .video) == .authorized
    else {
      stopAll()
      return ["active": false, "image": NSNull(), "sequence": 0, "error": "摄像头预览已因锁屏或权限变化停止"]
    }
    state.lock()
    let active = previewToken == token
    let buffer = active ? previewFrames : nil
    if active { heartbeat = ProcessInfo.processInfo.systemUptime }
    state.unlock()
    guard active else {
      return ["active": false, "image": NSNull(), "sequence": 0, "error": "摄像头预览已停止"]
    }
    guard let image = buffer?.latest() else {
      return ["active": true, "image": NSNull(), "sequence": 0, "error": NSNull()]
    }
    guard ProcessInfo.processInfo.systemUptime - image.capturedAt < 3 else {
      stopAll()
      return ["active": false, "image": NSNull(), "sequence": 0, "error": "摄像头画面已停止更新，请检查连接后重试"]
    }
    let ci = CIImage(
      bitmapData: image.bytes, bytesPerRow: image.width * 4,
      size: CGSize(width: image.width, height: image.height), format: .BGRA8,
      colorSpace: CGColorSpaceCreateDeviceRGB())
    guard let cg = imageContext.createCGImage(ci, from: ci.extent),
      let jpeg = NSBitmapImageRep(cgImage: cg).representation(
        using: .jpeg, properties: [.compressionFactor: 0.6])
    else {
      return [
        "active": true, "image": NSNull(), "sequence": image.sequence, "error": "无法生成摄像头预览画面",
      ]
    }
    // A late response must not expose a frame from a preview that was stopped.
    state.lock()
    let stillActive = previewToken == token
    state.unlock()
    guard stillActive, !orisCameraSessionBlocked() else {
      return ["active": false, "image": NSNull(), "sequence": 0, "error": "摄像头预览已停止"]
    }
    return [
      "active": true, "image": "data:image/jpeg;base64," + jpeg.base64EncodedString(),
      "sequence": image.sequence, "error": NSNull(),
    ]
  }
  func burst(
    _ id: String, bytes: UnsafeMutablePointer<UnsafeMutableRawPointer?>,
    width: UnsafeMutablePointer<Int32>, height: UnsafeMutablePointer<Int32>,
    count: UnsafeMutablePointer<Int32>
  ) -> Int32 {
    lifecycle.sync {
      let status = startSession(id)
      guard status == 0, let frames = frames else { return status }
      state.lock()
      activeBurstFrames = frames
      state.unlock()
      defer {
        state.lock()
        activeBurstFrames = nil
        if previewToken != nil {
          heartbeat = ProcessInfo.processInfo.systemUptime
        }
        state.unlock()
        if !previewActive { stopSession() }
      }
      guard let fresh = frames.freshBurst(), (3...8).contains(fresh.count) else {
        return orisCameraSessionBlocked() ? -8 : -5
      }
      let w = fresh[0].width
      let h = fresh[0].height
      guard fresh.allSatisfy({ $0.width == w && $0.height == h }) else { return -4 }
      let length = w * h * 4
      guard let pointer = malloc(length * fresh.count) else { return -6 }
      for (index, image) in fresh.enumerated() {
        image.bytes.withUnsafeBytes { source in
          _ = memcpy(pointer.advanced(by: index * length), source.baseAddress!, length)
        }
      }
      bytes.pointee = pointer
      width.pointee = Int32(w)
      height.pointee = Int32(h)
      count.pointee = Int32(fresh.count)
      return 0
    }
  }
}

@_cdecl("oris_camera_devices")
public func orisCameraDevices() -> UnsafeMutablePointer<CChar>? {
  let defaultID = AVCaptureDevice.default(for: .video)?.uniqueID
  return cameraJSON(
    OrisCamera.devices().map {
      ["id": $0.uniqueID, "name": $0.localizedName, "is_default": $0.uniqueID == defaultID]
        as [String: Any]
    })
}
// The Rust preview lease controls these native session operations.
@_cdecl("oris_camera_preview_start")
public func orisCameraPreviewStart(_ device: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
  cameraJSON(OrisCamera.shared.startPreview(String(cString: device)))
}
@_cdecl("oris_camera_preview_frame")
public func orisCameraPreviewFrame(_ token: UnsafePointer<CChar>) -> UnsafeMutablePointer<CChar>? {
  cameraJSON(OrisCamera.shared.previewFrame(String(cString: token)))
}
@_cdecl("oris_camera_preview_stop")
public func orisCameraPreviewStop(_ token: UnsafePointer<CChar>?) {
  if let token = token {
    OrisCamera.shared.stopPreview(String(cString: token))
  } else {
    OrisCamera.shared.stopAll()
  }
}
@_cdecl("oris_camera_burst")
public func orisCameraBurst(
  _ device: UnsafePointer<CChar>, _ bytes: UnsafeMutablePointer<UnsafeMutableRawPointer?>,
  _ width: UnsafeMutablePointer<Int32>, _ height: UnsafeMutablePointer<Int32>,
  _ count: UnsafeMutablePointer<Int32>
) -> Int32 {
  bytes.pointee = nil
  count.pointee = 0
  guard !Thread.isMainThread else { return -7 }
  return OrisCamera.shared.burst(
    String(cString: device), bytes: bytes, width: width, height: height, count: count)
}
