import AVFoundation
// Small macOS bridge: permissions, system events, camera frames, and Keychain access.
import AppKit
import ApplicationServices
import CoreAudio
import CoreMedia
import CoreVideo
import Security

private let stateLock = NSLock()
private var locked = false
private var sleeping = false
private var displaySleeping = false
private var inputPID: Int64 = -1
private var synthetic = false
private var initialized = false
private var clientActive = false
private var observers: [NSObjectProtocol] = []
private var eventTap: CFMachPort?
private var eventTapSource: CFRunLoopSource?
private var inputTapInstalled = false
private var blockCallback: (@convention(c) () -> Void)?
private var axObserver: AXObserver?
private var axPID: pid_t = 0
private var notificationsEnabled = false
private var banners: [[String: Any]] = []
private var activeBannerSignatures = Set<String>()
#if ISOLATED_RELEASE
  private let credentialService = "com.jaydenh.oris.release"
#else
  private let credentialService = "com.jaydenh.oris"
#endif
private let service = credentialService + ".owner-embedding.v1"

// Protect shared native state because system callbacks may run on different threads.
private func withState<T>(_ body: () -> T) -> T {
  stateLock.lock()
  defer { stateLock.unlock() }
  return body()
}

// Return an allocated JSON string. Rust must release it with oris_native_free.
private func jsonCString(_ object: Any) -> UnsafeMutablePointer<CChar>? {
  guard let data = try? JSONSerialization.data(withJSONObject: object),
    let value = String(data: data, encoding: .utf8)
  else { return nil }
  return strdup(value)
}

private func sessionLocked() -> Bool {
  guard let info = CGSessionCopyCurrentDictionary() as? [String: Any] else { return true }
  return (info["CGSSessionScreenIsLocked"] as? Bool ?? false)
    || !(info["kCGSSessionOnConsoleKey"] as? Bool ?? true)
}

private func permission() -> String {
  switch AVCaptureDevice.authorizationStatus(for: .video) {
  case .authorized: return "authorized"
  case .denied: return "denied"
  case .restricted: return "restricted"
  case .notDetermined: return "not_determined"
  @unknown default: return "unknown"
  }
}

// Permission preflights are read-only. They do not install observers, open an
// AV capture session, or request a privacy prompt.
@_cdecl("oris_permissions_snapshot")
public func orisPermissionsSnapshot() -> UnsafeMutablePointer<CChar>? {
  return jsonCString(
    [
      "camera": permission(), "accessibility": AXIsProcessTrusted(),
      "input_monitoring": CGPreflightListenEventAccess(),
    ] as [String: Any])
}

private func audioObjectIDs(
  _ object: AudioObjectID, selector: AudioObjectPropertySelector,
  scope: AudioObjectPropertyScope
) -> (ids: [AudioObjectID]?, error: OSStatus) {
  var address = AudioObjectPropertyAddress(
    mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
  var size: UInt32 = 0
  let sizeStatus = AudioObjectGetPropertyDataSize(object, &address, 0, nil, &size)
  guard sizeStatus == noErr else { return (nil, sizeStatus) }
  let stride = MemoryLayout<AudioObjectID>.stride
  guard Int(size) % stride == 0, Int(size) <= stride * 4_096 else {
    return (nil, kAudioHardwareBadPropertySizeError)
  }
  if size == 0 { return ([], noErr) }
  var ids = [AudioObjectID](repeating: kAudioObjectUnknown, count: Int(size) / stride)
  let status = ids.withUnsafeMutableBytes { storage in
    AudioObjectGetPropertyData(object, &address, 0, nil, &size, storage.baseAddress!)
  }
  guard status == noErr else { return (nil, status) }
  guard Int(size) % stride == 0, Int(size) / stride <= ids.count else {
    return (nil, kAudioHardwareBadPropertySizeError)
  }
  return (Array(ids.prefix(Int(size) / stride)), noErr)
}

private func audioUInt32(
  _ object: AudioObjectID, selector: AudioObjectPropertySelector,
  scope: AudioObjectPropertyScope = kAudioObjectPropertyScopeGlobal
) -> (value: UInt32?, error: OSStatus) {
  var address = AudioObjectPropertyAddress(
    mSelector: selector, mScope: scope, mElement: kAudioObjectPropertyElementMain)
  var size = UInt32(MemoryLayout<UInt32>.size)
  var value: UInt32 = 0
  let status = AudioObjectGetPropertyData(object, &address, 0, nil, &size, &value)
  guard status == noErr else { return (nil, status) }
  guard size == UInt32(MemoryLayout<UInt32>.size) else {
    return (nil, kAudioHardwareBadPropertySizeError)
  }
  return (value, noErr)
}

// Inspect HAL state only. This creates no input AudioUnit/IOProc, captures no
// samples, and never requests microphone permission. A duplex device's output
// activity alone is insufficient: one of its input streams must be active.
// Check whether an input device is active; do not record microphone audio.
private func microphoneActivity() -> (busy: Bool, status: String, detail: String) {
  let devices = audioObjectIDs(
    AudioObjectID(kAudioObjectSystemObject),
    selector: kAudioHardwarePropertyDevices, scope: kAudioObjectPropertyScopeGlobal)
  guard let devices = devices.ids else {
    return (false, "unknown", "CoreAudio could not enumerate devices (status \(devices.error))")
  }
  var failure: OSStatus?
  for device in devices where device != kAudioObjectUnknown {
    let streams = audioObjectIDs(
      device, selector: kAudioDevicePropertyStreams, scope: kAudioObjectPropertyScopeInput)
    guard let streams = streams.ids else {
      failure = streams.error
      continue
    }
    if streams.isEmpty { continue }
    let running = audioUInt32(device, selector: kAudioDevicePropertyDeviceIsRunningSomewhere)
    guard let running = running.value else {
      failure = running.error
      continue
    }
    if running == 0 { continue }
    for stream in streams {
      let direction = audioUInt32(stream, selector: kAudioStreamPropertyDirection)
      guard let direction = direction.value else {
        failure = direction.error
        continue
      }
      if direction != 1 { continue }
      let active = audioUInt32(stream, selector: kAudioStreamPropertyIsActive)
      guard let active = active.value else {
        failure = active.error
        continue
      }
      if active != 0 { return (true, "available", "An input audio stream is currently active") }
    }
  }
  if let failure {
    return (
      false, "unknown", "CoreAudio could not determine all input stream states (status \(failure))"
    )
  }
  return (false, "available", "No active input audio stream was detected")
}

// Called on the main queue after releasing stateLock. The Rust callback must
// only signal cancellation; it must never wait for an audio or camera worker.
func orisCameraSessionBlocked() -> Bool {
  withState { locked || sleeping || displaySleeping } || sessionLocked()
}
private func signalBlocked() {
  orisCodeAlertsBlocked()
  orisCaptionHide()
  OrisCamera.shared.stopAll()
  blockCallback?()
}

@_cdecl("oris_set_block_callback")
public func orisSetBlockCallback(_ callback: (@convention(c) () -> Void)?) {
  DispatchQueue.main.async {
    blockCallback = callback
    let blocked = withState { locked || sleeping || displaySleeping || sessionLocked() }
    if blocked { signalBlocked() }
  }
}

// Observe input events and their source. This does not store typed text.
private func installInputTap() {
  guard AXIsProcessTrusted(), CGPreflightListenEventAccess() else {
    if let source = eventTapSource {
      CFRunLoopRemoveSource(CFRunLoopGetMain(), source, .commonModes)
    }
    if let tap = eventTap {
      CGEvent.tapEnable(tap: tap, enable: false)
      CFMachPortInvalidate(tap)
    }
    eventTapSource = nil
    eventTap = nil
    withState {
      inputTapInstalled = false
      inputPID = -1
      synthetic = true
    }
    return
  }
  guard eventTap == nil else { return }
  let types: [CGEventType] = [
    .keyDown, .leftMouseDown, .rightMouseDown, .mouseMoved, .scrollWheel, .flagsChanged,
  ]
  let mask = types.reduce(CGEventMask(0)) { $0 | (CGEventMask(1) << $1.rawValue) }
  let callback: CGEventTapCallBack = { _, type, event, _ in
    if type == .tapDisabledByTimeout || type == .tapDisabledByUserInput {
      if AXIsProcessTrusted(), CGPreflightListenEventAccess(), let tap = eventTap {
        CGEvent.tapEnable(tap: tap, enable: true)
      }
      return Unmanaged.passUnretained(event)
    }
    let pid = event.getIntegerValueField(.eventSourceUnixProcessID)
    let source = event.getIntegerValueField(.eventSourceStateID)
    let tag = event.getIntegerValueField(.eventSourceUserData)
    withState {
      inputPID = pid
      synthetic = source == Int64(CGEventSourceStateID.privateState.rawValue) || tag != 0 || pid > 0
    }
    return Unmanaged.passUnretained(event)
  }
  if let tap = CGEvent.tapCreate(
    tap: .cgSessionEventTap, place: .headInsertEventTap,
    options: .listenOnly, eventsOfInterest: mask,
    callback: callback, userInfo: nil)
  {
    guard let source = CFMachPortCreateRunLoopSource(nil, tap, 0) else {
      CFMachPortInvalidate(tap)
      return
    }
    eventTap = tap
    eventTapSource = source
    withState { inputTapInstalled = true }
    CFRunLoopAddSource(CFRunLoopGetMain(), source, .commonModes)
    CGEvent.tapEnable(tap: tap, enable: true)
  }
}

private func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
  var value: CFTypeRef?
  guard AXUIElementCopyAttributeValue(element, key as CFString, &value) == .success else {
    return nil
  }
  return value
}

// Walk a limited part of the Accessibility tree to collect visible text.
private func textLeaves(_ element: AXUIElement, depth: Int = 0, budget: inout Int) -> [String] {
  guard depth < 9, budget > 0 else { return [] }
  budget -= 1
  var result: [String] = []
  let role = attribute(element, kAXRoleAttribute) as? String ?? ""
  if role == kAXStaticTextRole {
    for key in [kAXValueAttribute, kAXTitleAttribute, kAXDescriptionAttribute] {
      if let text = attribute(element, key) as? String,
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      {
        if !result.contains(text) { result.append(String(text.prefix(4096))) }
      }
    }
  }
  if let children = attribute(element, kAXChildrenAttribute) as? [AXUIElement] {
    for child in children.prefix(50) {
      result += textLeaves(child, depth: depth + 1, budget: &budget)
    }
  }
  return result
}

// Read currently visible notification text without taking a screenshot.
private func snapshotBanners() {
  guard notificationsEnabled, axPID != 0 else { return }
  let app = AXUIElementCreateApplication(axPID)
  guard let windows = attribute(app, kAXWindowsAttribute) as? [AXUIElement] else { return }
  var visibleSignatures = Set<String>()
  for window in windows.prefix(6) {
    // Banner windows are small. Do not scrape the user's expanded notification history.
    var size = CGSize.zero
    guard let value = attribute(window, kAXSizeAttribute), CFGetTypeID(value) == AXValueGetTypeID(),
      AXValueGetValue(unsafeBitCast(value, to: AXValue.self), .cgSize, &size),
      size.width > 0, size.width < 650, size.height > 0, size.height < 380
    else { continue }
    var budget = 100
    let strings = textLeaves(window, budget: &budget)
    guard strings.count >= 2 else { continue }
    let signature = strings.joined(separator: "\u{1f}")
    visibleSignatures.insert(signature)
    guard !activeBannerSignatures.contains(signature) else { continue }
    let sourceLabel = strings[0]
    let source =
      NSWorkspace.shared.runningApplications.first {
        $0.localizedName?.caseInsensitiveCompare(sourceLabel) == .orderedSame
      }?.bundleIdentifier ?? "com.apple.notificationcenterui"
    let item: [String: Any] = [
      "id": "ax-" + UUID().uuidString,
      "source": source, "title": strings[1], "body": strings.dropFirst(2).joined(separator: "\n"),
      "timestamp": Int64(Date().timeIntervalSince1970 * 1000),
    ]
    withState {
      banners.append(item)
      if banners.count > 128 { banners.removeFirst(banners.count - 128) }
    }
  }
  activeBannerSignatures = visibleSignatures
}

private func installAXObserver() {
  guard notificationsEnabled, AXIsProcessTrusted() else { return }
  guard
    let app = NSRunningApplication.runningApplications(
      withBundleIdentifier: "com.apple.notificationcenterui"
    ).first
  else { return }
  if axPID == app.processIdentifier, axObserver != nil { return }
  if let previous = axObserver {
    CFRunLoopRemoveSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(previous), .commonModes)
  }
  axPID = app.processIdentifier
  var observer: AXObserver?
  let callback: AXObserverCallback = { _, _, _, _ in snapshotBanners() }
  guard AXObserverCreate(axPID, callback, &observer) == .success, let observer else { return }
  axObserver = observer
  let target = AXUIElementCreateApplication(axPID)
  for name in [
    kAXWindowCreatedNotification, kAXLayoutChangedNotification, kAXFocusedWindowChangedNotification,
  ] {
    AXObserverAddNotification(observer, target, name as CFString, nil)
  }
  CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(observer), .commonModes)
}

@_cdecl("oris_native_initialize")
public func orisNativeInitialize() {
  let shouldStart = withState { () -> Bool in
    if initialized { return false }
    initialized = true
    locked = sessionLocked()
    return true
  }
  guard shouldStart else { return }
  DispatchQueue.main.async {
    withState { clientActive = NSApp.isActive }
    let center = DistributedNotificationCenter.default()
    for name in ["com.apple.screenIsLocked", "com.apple.screenIsUnlocked"] {
      observers.append(
        center.addObserver(forName: NSNotification.Name(name), object: nil, queue: .main) { note in
          let isLocked = note.name.rawValue.hasSuffix("screenIsLocked")
          withState { locked = isLocked }
          if isLocked { signalBlocked() }
        })
    }
    let workspace = NSWorkspace.shared.notificationCenter
    observers.append(
      workspace.addObserver(forName: NSWorkspace.willSleepNotification, object: nil, queue: .main) {
        _ in
        withState { sleeping = true }
        signalBlocked()
      })
    observers.append(
      workspace.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) {
        _ in
        withState {
          sleeping = false
          locked = sessionLocked()
        }
      })
    observers.append(
      workspace.addObserver(
        forName: NSWorkspace.screensDidSleepNotification, object: nil, queue: .main
      ) { _ in
        withState { displaySleeping = true }
        signalBlocked()
      })
    observers.append(
      workspace.addObserver(
        forName: NSWorkspace.screensDidWakeNotification, object: nil, queue: .main
      ) { _ in
        withState {
          displaySleeping = false
          locked = sessionLocked()
        }
      })
    observers.append(
      workspace.addObserver(
        forName: NSWorkspace.sessionDidResignActiveNotification, object: nil, queue: .main
      ) { _ in
        withState { locked = true }
        signalBlocked()
      })
    observers.append(
      workspace.addObserver(
        forName: NSWorkspace.sessionDidBecomeActiveNotification, object: nil, queue: .main
      ) { _ in withState { locked = sessionLocked() } })
    installInputTap()
  }
}

// Read output state without changing the user's mute or volume preferences.
private func systemOutputMuted() -> Bool {
  guard
    let device = audioUInt32(
      AudioObjectID(kAudioObjectSystemObject),
      selector: kAudioHardwarePropertyDefaultOutputDevice
    ).value,
    device != kAudioObjectUnknown
  else { return true }
  if audioUInt32(
    device, selector: kAudioDevicePropertyMute,
    scope: kAudioDevicePropertyScopeOutput
  ).value == 1 {
    return true
  }
  var address = AudioObjectPropertyAddress(
    mSelector: kAudioDevicePropertyVolumeScalar,
    mScope: kAudioDevicePropertyScopeOutput, mElement: kAudioObjectPropertyElementMain)
  var volume: Float32 = 1
  var size = UInt32(MemoryLayout<Float32>.size)
  if AudioObjectGetPropertyData(device, &address, 0, nil, &size, &volume) == noErr {
    return volume <= 0
  }
  // Fixed-volume digital outputs may expose neither scalar volume nor mute.
  return false
}

// Detect whether a specific CoreAudio device is the Mac's internal built-in speaker
// (distinguishing wired 3.5mm headphones `'hdpn'` and Bluetooth/USB headsets).
// Returns: 1 = built-in speaker, 0 = external/headphones, -1 = unknown.
private func audioDeviceBuiltinState(_ device: AudioObjectID) -> Int32 {
  guard
    let transport = audioUInt32(device, selector: kAudioDevicePropertyTransportType).value
  else { return -1 }
  if transport != kAudioDeviceTransportTypeBuiltIn {
    return 0
  }
  if let source = audioUInt32(
    device, selector: kAudioDevicePropertyDataSource,
    scope: kAudioDevicePropertyScopeOutput
  ).value {
    let wiredHeadphones: UInt32 = 0x6864706E // 'hdpn'
    if source == wiredHeadphones {
      return 0
    }
  }
  return 1
}

private func audioDeviceHasOutputStreams(_ device: AudioObjectID) -> Bool {
  var address = AudioObjectPropertyAddress(
    mSelector: kAudioDevicePropertyStreams,
    mScope: kAudioDevicePropertyScopeOutput,
    mElement: kAudioObjectPropertyElementMain
  )
  var size: UInt32 = 0
  let status = AudioObjectGetPropertyDataSize(device, &address, 0, nil, &size)
  return status == noErr && size > 0
}

private func audioDeviceName(_ device: AudioObjectID) -> String? {
  var address = AudioObjectPropertyAddress(
    mSelector: kAudioObjectPropertyName,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain
  )
  var raw: Unmanaged<CFString>?
  var size = UInt32(MemoryLayout<Unmanaged<CFString>?>.size)
  let status = withUnsafeMutablePointer(to: &raw) { ptr in
    AudioObjectGetPropertyData(device, &address, 0, nil, &size, ptr)
  }
  guard status == noErr, let cf = raw?.takeRetainedValue() else { return nil }
  return cf as String
}

private func systemOutputIsBuiltinSpeaker() -> Bool {
  guard
    let device = audioUInt32(
      AudioObjectID(kAudioObjectSystemObject),
      selector: kAudioHardwarePropertyDefaultOutputDevice
    ).value,
    device != kAudioObjectUnknown
  else { return false }
  return audioDeviceBuiltinState(device) == 1
}

@_cdecl("oris_output_device_builtin_state")
public func orisOutputDeviceBuiltinState(_ rawName: UnsafePointer<CChar>?) -> Int32 {
  let requested = rawName.map { String(cString: $0).trimmingCharacters(in: .whitespacesAndNewlines) } ?? ""
  if requested.isEmpty || requested == "default" {
    guard
      let device = audioUInt32(
        AudioObjectID(kAudioObjectSystemObject),
        selector: kAudioHardwarePropertyDefaultOutputDevice
      ).value,
      device != kAudioObjectUnknown
    else { return -1 }
    return audioDeviceBuiltinState(device)
  }
  var address = AudioObjectPropertyAddress(
    mSelector: kAudioHardwarePropertyDevices,
    mScope: kAudioObjectPropertyScopeGlobal,
    mElement: kAudioObjectPropertyElementMain
  )
  var size: UInt32 = 0
  guard AudioObjectGetPropertyDataSize(
    AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size
  ) == noErr, size > 0 else { return -1 }
  let count = Int(size) / MemoryLayout<AudioObjectID>.size
  var devices = Array(repeating: AudioObjectID(0), count: count)
  guard AudioObjectGetPropertyData(
    AudioObjectID(kAudioObjectSystemObject), &address, 0, nil, &size, &devices
  ) == noErr else { return -1 }
  for device in devices {
    guard audioDeviceHasOutputStreams(device), let name = audioDeviceName(device) else { continue }
    if name == requested {
      return audioDeviceBuiltinState(device)
    }
  }
  return -1
}

// Best-effort read-only check of macOS Focus / Do Not Disturb assertions without prompting.
private func systemFocusState() -> (active: Bool, status: String) {
  let url = FileManager.default.homeDirectoryForCurrentUser
    .appendingPathComponent("Library/DoNotDisturb/DB/Assertions.json")
  do {
    let data = try Data(contentsOf: url)
    guard
      let root = try JSONSerialization.jsonObject(with: data) as? [String: Any],
      let entries = root["data"] as? [[String: Any]]
    else { return (false, "unavailable") }
    let active = entries.contains { entry in
      if let records = entry["storeAssertionRecords"] as? [[String: Any]] {
        return !records.isEmpty
      }
      return false
    }
    return (active, "available")
  } catch let error as NSError {
    if error.domain == NSCocoaErrorDomain && error.code == NSFileReadNoPermissionError {
      return (false, "permission_required")
    }
    if error.domain == NSPOSIXErrorDomain && (error.code == Int(EACCES) || error.code == Int(EPERM)) {
      return (false, "permission_required")
    }
    return (false, "unavailable")
  }
}

@_cdecl("oris_native_snapshot")
public func orisNativeSnapshot() -> UnsafeMutablePointer<CChar>? {
  let inputTypes: [CGEventType] = [
    .keyDown, .keyUp, .flagsChanged, .mouseMoved,
    .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .leftMouseDragged,
    .rightMouseDragged, .scrollWheel, .otherMouseDown, .otherMouseUp, .otherMouseDragged,
    .tabletPointer, .tabletProximity,
  ]
  let idle =
    inputTypes.map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }
    .filter { $0.isFinite && $0 >= 0 }.min() ?? 0
  let externalCameraBusy =
    AVCaptureDevice.default(for: .video)?.isInUseByAnotherApplication ?? false
  let microphone = microphoneActivity()
  let focus = systemFocusState()
  DispatchQueue.main.async {
    installInputTap()
    if notificationsEnabled { installAXObserver() }
  }
  return jsonCString(
    withState {
      [
        "client_active": clientActive,
        "output_muted": systemOutputMuted(),
        "output_builtin_speaker": systemOutputIsBuiltinSpeaker(),
        "focus_active": focus.active,
        "focus_status": focus.status,
        "locked": locked || sleeping || displaySleeping || sessionLocked(),
        "idle_seconds": idle,
        "input_source_pid": inputPID, "input_is_synthetic": synthetic,
        "accessibility": AXIsProcessTrusted(), "camera_permission": permission(),
        "camera_busy": externalCameraBusy, "camera_preview_active": OrisCamera.shared.previewActive,
        "microphone_busy": microphone.busy, "microphone_status": microphone.status,
        "microphone_detail": microphone.detail,
        "input_monitoring": CGPreflightListenEventAccess(), "input_tap_active": inputTapInstalled,
        "sleeping": sleeping || displaySleeping,
      ] as [String: Any]
    })
}

@_cdecl("oris_native_free")
public func orisNativeFree(_ pointer: UnsafeMutableRawPointer?) { free(pointer) }

@_cdecl("oris_request_camera_permission")
public func orisRequestCameraPermission() {
  guard AVCaptureDevice.authorizationStatus(for: .video) == .notDetermined else { return }
  DispatchQueue.main.async { AVCaptureDevice.requestAccess(for: .video) { _ in } }
}

@_cdecl("oris_request_accessibility_permission")
public func orisRequestAccessibilityPermission() {
  DispatchQueue.main.async {
    guard !AXIsProcessTrusted() else { return }
    let options =
      [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
    _ = AXIsProcessTrustedWithOptions(options)
  }
}

@_cdecl("oris_request_input_monitoring_permission")
public func orisRequestInputMonitoringPermission() {
  DispatchQueue.main.async {
    guard !CGPreflightListenEventAccess() else { return }
    _ = CGRequestListenEventAccess()
  }
}

@_cdecl("oris_notifications_enable")
public func orisNotificationsEnable(_ enabled: Int32) {
  DispatchQueue.main.async {
    notificationsEnabled = enabled != 0
    if notificationsEnabled {
      installAXObserver()
      snapshotBanners()
    } else {
      if let previous = axObserver {
        CFRunLoopRemoveSource(
          CFRunLoopGetMain(), AXObserverGetRunLoopSource(previous), .commonModes)
        axObserver = nil
        axPID = 0
      }
      withState { banners.removeAll() }
      activeBannerSignatures.removeAll()
    }
  }
}

// Transfer buffered banner observations to Rust, then clear only this in-memory buffer.
@_cdecl("oris_notifications_drain")
public func orisNotificationsDrain() -> UnsafeMutablePointer<CChar>? {
  return jsonCString(
    withState {
      let result = banners
      banners.removeAll()
      return result
    })
}

// Legacy login Keychain ignores some per-query UI flags. Serialize access and
// disable process-wide interaction unless a user explicitly asks to restore access.
private let keychainLock = NSLock()
private func keychainAccess(_ allowUI: Bool, _ work: () -> OSStatus) -> OSStatus {
  keychainLock.lock()
  defer {
    SecKeychainSetUserInteractionAllowed(false)
    keychainLock.unlock()
  }
  SecKeychainSetUserInteractionAllowed(allowUI)
  return work()
}
private func keychainQuery(_ serviceName: String, _ account: String) -> [String: Any] {
  [
    kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: serviceName,
    kSecAttrAccount as String: account,
  ]
}
private func readKeychain(
  _ serviceName: String, _ account: String, _ allowUI: Bool,
  _ output: UnsafeMutablePointer<UnsafeMutableRawPointer?>, _ size: UnsafeMutablePointer<Int32>
) -> OSStatus {
  keychainAccess(allowUI) {
    var query = keychainQuery(serviceName, account)
    query[kSecReturnData as String] = true
    var result: CFTypeRef?
    let status = SecItemCopyMatching(query as CFDictionary, &result)
    guard status == errSecSuccess, let data = result as? Data else { return status }
    guard let pointer = malloc(data.count) else { return -1 }
    data.copyBytes(to: pointer.assumingMemoryBound(to: UInt8.self), count: data.count)
    output.pointee = pointer
    size.pointee = Int32(data.count)
    return 0
  }
}
private func writeKeychain(_ serviceName: String, _ account: String, _ data: Data) -> OSStatus {
  keychainAccess(true) {
    let query = keychainQuery(serviceName, account)
    let status = SecItemUpdate(
      query as CFDictionary, [kSecValueData as String: data] as CFDictionary)
    if status != errSecItemNotFound { return status }
    var item = query
    item[kSecValueData as String] = data
    item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    return SecItemAdd(item as CFDictionary, nil)
  }
}
@_cdecl("oris_identity_read")
public func orisIdentityRead(
  _ output: UnsafeMutablePointer<UnsafeMutableRawPointer?>, _ size: UnsafeMutablePointer<Int32>,
  _ allowUI: Int32
) -> Int32 {
  readKeychain(service, "owner", allowUI != 0, output, size)
}
@_cdecl("oris_identity_write")
public func orisIdentityWrite(_ input: UnsafeRawPointer, _ size: Int32) -> Int32 {
  guard size > 0, size <= 8192 else { return -1 }
  return writeKeychain(service, "owner", Data(bytes: input, count: Int(size)))
}
@_cdecl("oris_identity_forget")
public func orisIdentityForget() -> Int32 {
  keychainAccess(true) {
    let status = SecItemDelete(keychainQuery(service, "owner") as CFDictionary)
    return status == errSecItemNotFound ? 0 : status
  }
}
@_cdecl("oris_secret_read")
public func orisSecretRead(
  _ name: UnsafePointer<CChar>, _ output: UnsafeMutablePointer<UnsafeMutableRawPointer?>,
  _ size: UnsafeMutablePointer<Int32>, _ allowUI: Int32
) -> Int32 {
  readKeychain(credentialService, String(cString: name), allowUI != 0, output, size)
}
@_cdecl("oris_secret_write")
public func orisSecretWrite(_ name: UnsafePointer<CChar>, _ input: UnsafeRawPointer, _ size: Int32)
  -> Int32
{
  guard size > 0, size <= 32768 else { return -1 }
  return writeKeychain(
    credentialService, String(cString: name), Data(bytes: input, count: Int(size)))
}
@_cdecl("oris_secret_delete")
public func orisSecretDelete(_ name: UnsafePointer<CChar>) -> Int32 {
  keychainAccess(true) {
    let status = SecItemDelete(
      keychainQuery(credentialService, String(cString: name)) as CFDictionary)
    return status == errSecItemNotFound ? 0 : status
  }
}

// Show the native file chooser only in response to a user click.
@_cdecl("oris_choose_script")
public func orisChooseScript() -> UnsafeMutablePointer<CChar>? {
  var path: String? = nil
  let show = {
    let panel = NSOpenPanel()
    panel.title = orisUI("选择要运行的脚本或程序")
    panel.prompt = orisUI("选择")
    panel.canChooseDirectories = false
    panel.allowsMultipleSelection = false
    orisScriptPanel = panel
    if panel.runModal() == .OK { path = panel.url?.path }
    orisScriptPanel = nil
  }
  if Thread.isMainThread { show() } else { DispatchQueue.main.sync(execute: show) }
  return jsonCString(["path": path as Any? ?? NSNull()])
}

// These notifications also fire while the status-menu tracking loop is open.
@_cdecl("oris_set_activity_callback")
public func orisSetActivityCallback(_ callback: (@convention(c) () -> Void)?) {
  DispatchQueue.main.async {
    observers.append(
      NotificationCenter.default.addObserver(
        forName: NSApplication.didBecomeActiveNotification, object: NSApp, queue: nil
      ) { _ in
        withState { clientActive = true }
        callback?()
      })
    observers.append(
      NotificationCenter.default.addObserver(
        forName: NSApplication.didResignActiveNotification, object: NSApp, queue: nil
      ) { _ in
        withState { clientActive = false }
        callback?()
      })
    observers.append(
      NotificationCenter.default.addObserver(
        forName: NSMenu.didBeginTrackingNotification, object: nil, queue: nil
      ) { note in
        guard let menu = note.object as? NSMenu else { return }
        // Match our own tray menu, not a text-field or system context menu.
        let titles = Set(menu.items.map { $0.title })
        if (titles.contains("打开 ORIS") && titles.contains("退出 ORIS"))
          || (titles.contains("Open ORIS") && titles.contains("Quit ORIS"))
        {
          callback?()
        }
      })
  }
}

// Independent user-session host: AppKit owns the main thread without a WebView.
@_cdecl("oris_session_run")
public func orisSessionRun() {
  let application = NSApplication.shared
  application.setActivationPolicy(.accessory)
  application.run()
}

@_cdecl("oris_session_stop")
public func orisSessionStop() {
  DispatchQueue.main.async {
    if orisPendingTermination {
      NSApplication.shared.reply(toApplicationShouldTerminate: true)
      return
    }
    NSApplication.shared.stop(nil)
    let event = NSEvent.otherEvent(
      with: .applicationDefined, location: .zero,
      modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
      subtype: 0, data1: 0, data2: 0)
    if let event = event { NSApplication.shared.postEvent(event, atStart: true) }
  }
}

@_cdecl("oris_session_dispatch")
public func orisSessionDispatch(
  _ callback: @escaping @convention(c) (UnsafeMutableRawPointer?) -> Void,
  _ context: UnsafeMutableRawPointer?
) {
  DispatchQueue.main.async { callback(context) }
}

@_cdecl("oris_user_session_blocked")
public func orisUserSessionBlocked() -> Int32 {
  return sessionLocked() || withState { locked || sleeping || displaySleeping } ? 1 : 0
}

private var orisSessionAction: (@convention(c) (Int32) -> Void)?
private var orisPendingTermination = false
private var orisSessionDelegate: OrisSessionDelegate?
private var orisTerminationSignals: [DispatchSourceSignal] = []
private final class OrisSessionDelegate: NSObject, NSApplicationDelegate {
  func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool
  {
    orisSessionAction?(1)
    return false
  }
  func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
    orisPendingTermination = true
    orisSessionAction?(4)
    return .terminateLater
  }
}
@_cdecl("oris_session_set_actions")
public func orisSessionSetActions(_ callback: (@convention(c) (Int32) -> Void)?) {
  let install = {
    orisSessionAction = callback
    let delegate = OrisSessionDelegate()
    orisSessionDelegate = delegate
    NSApplication.shared.delegate = delegate
    if orisTerminationSignals.isEmpty {
      for number in [SIGTERM, SIGINT] {
        signal(number, SIG_IGN)
        let source = DispatchSource.makeSignalSource(signal: number, queue: .main)
        source.setEventHandler { orisSessionAction?(4) }
        source.resume()
        orisTerminationSignals.append(source)
      }
    }
  }
  if Thread.isMainThread { install() } else { DispatchQueue.main.async(execute: install) }
}

// CoreAudio tracks the attenuation request per client and output device.
private typealias DuckOutput = @convention(c) (
  AudioDeviceID, Float32, UnsafePointer<AudioTimeStamp>?, Float32
) -> OSStatus
private let duckOutput: DuckOutput? = {
  guard let symbol = dlsym(UnsafeMutableRawPointer(bitPattern: -2), "AudioDeviceDuck")
  else { return nil }
  return unsafeBitCast(symbol, to: DuckOutput.self)
}()

@_cdecl("oris_begin_media_duck")
func orisBeginMediaDuck() -> AudioDeviceID {
  guard let duckOutput,
    let device = audioUInt32(AudioObjectID(kAudioObjectSystemObject),
      selector: kAudioHardwarePropertyDefaultOutputDevice).value,
    device != kAudioObjectUnknown,
    duckOutput(device, 0.25, nil, 0.15) == noErr
  else { return kAudioObjectUnknown }
  return device
}

@_cdecl("oris_end_media_duck")
func orisEndMediaDuck(_ device: AudioDeviceID) {
  _ = duckOutput?(device, 1, nil, 0.35)
}

// Route Paste through the focused editor, leaving clipboard contents inside AppKit.
@_cdecl("oris_paste_into_webview")
func orisPasteIntoWebview(_ raw: UnsafeMutableRawPointer) -> Bool {
  let view = Unmanaged<NSView>.fromOpaque(raw).takeUnretainedValue()
  guard let window = view.window, window.isKeyWindow,
    let editor = window.firstResponder as? NSView,
    editor === view || editor.isDescendant(of: view)
  else { return false }
  return NSApp.sendAction(NSSelectorFromString("paste:"), to: nil, from: nil)
}
