// Non-activating floating caption capsule for live speech subtitles and pure-subtitle fallback.
import AppKit

struct OrisCaptionPayload: Decodable {
  let id: String
  let source: String
  let text: String
  let subtitle_only: Bool
  let notice: String?
  let is_reminder: Bool
  let duration_ms: UInt64
}

private enum OrisCaptionColors {
  static let tint = NSColor(srgbRed: 0.075, green: 0.075, blue: 0.095, alpha: 0.66)
  static let foreground = NSColor(srgbRed: 0.95, green: 0.94, blue: 0.98, alpha: 1)
  static let secondary = NSColor(srgbRed: 0.72, green: 0.69, blue: 0.79, alpha: 1)
  static let accent = NSColor(srgbRed: 0.82, green: 0.68, blue: 0.97, alpha: 1)
}

private final class OrisCaptionPanel: NSPanel {
  var editing = false
  override var canBecomeKey: Bool { editing }
  override var canBecomeMain: Bool { false }
}

private final class CaptionButton: NSButton {
  override func resetCursorRects() { super.resetCursorRects(); if isEnabled { addCursorRect(bounds, cursor: .pointingHand) } }
}

private final class CaptionCloseButton: NSButton {
  override func resetCursorRects() { super.resetCursorRects(); addCursorRect(bounds, cursor: .pointingHand) }
  override func draw(_ dirtyRect: NSRect) {
    NSColor.white.withAlphaComponent(isHighlighted ? 0.24 : 0.12).setFill()
    NSBezierPath(ovalIn: bounds.insetBy(dx: 3, dy: 3)).fill()
    let x = bounds.midX, y = bounds.midY, radius: CGFloat = 4.5
    let path = NSBezierPath()
    path.move(to: NSPoint(x:x-radius,y:y-radius)); path.line(to:NSPoint(x:x+radius,y:y+radius))
    path.move(to: NSPoint(x:x-radius,y:y+radius)); path.line(to:NSPoint(x:x+radius,y:y-radius))
    path.lineWidth = 1.8; path.lineCapStyle = .round
    NSColor.white.setStroke(); path.stroke()
  }
}
private final class CaptionChoices: NSPopUpButton {
  override func resetCursorRects() { super.resetCursorRects(); addCursorRect(bounds,cursor:.pointingHand) }
}
private final class CaptionDocument: NSView {
  override var isFlipped: Bool { true }
}

private final class OrisCaptionView: NSView {
  let payload: OrisCaptionPayload
  let source: NSTextField
  let notice: NSTextField
  let body = NSTextView()
  let scroll = NSScrollView()
  let close = CaptionCloseButton()
  let later = CaptionButton()
  let skip = CaptionButton()
  let handled = CaptionButton()
  let choices = CaptionChoices()
  let confirm = CaptionButton()
  let cancel = CaptionButton()
  let ring = CAShapeLayer()
  var onAction: ((String, String) -> Void)?
  var editing = false
  private var glyphs = [NSRange]()
  private var first = 0
  private let born = ProcessInfo.processInfo.systemUptime
  private var finishedAt: TimeInterval?
  private var lastTick = ProcessInfo.processInfo.systemUptime
  private var remaining = 5.0
  private var pinned = false
  private var fadeStarted: TimeInterval?
  private var bodyHeight: CGFloat = 24
  override var isFlipped: Bool { true }

  init(_ p: OrisCaptionPayload, width: CGFloat, maxHeight: CGFloat) {
    payload = p
    source = NSTextField(labelWithString: p.source.isEmpty ? "ORIS" : p.source)
    notice = NSTextField(labelWithString: p.notice ?? "")
    super.init(frame: NSRect(x: 0, y: 0, width: width, height: 120))
    wantsLayer = true
    let glass = NSVisualEffectView(frame: bounds)
    glass.autoresizingMask = [.width, .height]
    glass.material = .hudWindow
    glass.blendingMode = .behindWindow
    glass.state = .active
    addSubview(glass)
    layer?.masksToBounds = true
    layer?.cornerRadius = 14
    layer?.cornerCurve = .continuous
    // Put the tint above the backdrop material so bright windows cannot wash out the text.
    let tint = NSView(frame: bounds)
    tint.autoresizingMask = [.width, .height]
    tint.wantsLayer = true
    tint.layer?.backgroundColor = OrisCaptionColors.tint.cgColor
    addSubview(tint)
    appearance = NSAppearance(named: .darkAqua)
    source.font = .systemFont(ofSize: 12, weight: .semibold)
    source.textColor = OrisCaptionColors.accent
    notice.font = .systemFont(ofSize: 11)
    notice.textColor = OrisCaptionColors.secondary
    body.isEditable = false
    body.isSelectable = true
    body.drawsBackground = false
    body.textContainerInset = .zero
    body.isVerticallyResizable = true
    body.textContainer?.lineFragmentPadding = 0
    body.textContainer?.widthTracksTextView = true
    scroll.drawsBackground = false
    scroll.hasVerticalScroller = true
    scroll.autohidesScrollers = true
    scroll.scrollerStyle = .overlay
    let w = width - 34
    body.frame = NSRect(x: 0, y: 0, width: w, height: 24)
    body.textContainer?.containerSize = NSSize(width: w, height: CGFloat.greatestFiniteMagnitude)
    body.textStorage?.setAttributedString(NSAttributedString(string: p.text, attributes: [
      .font: NSFont.systemFont(ofSize: 15, weight: .medium), .foregroundColor: NSColor.clear
    ]))
    if let manager = body.layoutManager, let container = body.textContainer {
      manager.ensureLayout(for: container)
      bodyHeight = max(24, ceil(manager.usedRect(for: container).height) + 4)
    }
    body.minSize = NSSize(width: 0, height: bodyHeight)
    body.setFrameSize(NSSize(width: w, height: bodyHeight))
    let document = CaptionDocument(frame: body.frame)
    document.addSubview(body)
    scroll.documentView = document
    var location = 0
    for character in p.text {
      let length = String(character).utf16.count
      glyphs.append(NSRange(location: location, length: length))
      location += length
    }
    for (button, title, action) in [
      (later, "稍后提醒我", #selector(chooseTime)), (skip, "跳过", #selector(skipAction)),
      (handled, "已处理", #selector(handledAction)), (confirm, "确定", #selector(schedule)),
      (cancel, "取消", #selector(cancelEditing))
    ] {
      button.title = orisUI(title)
      button.bezelStyle = .rounded
      button.controlSize = .small
      button.target = self
      button.action = action
    }
    close.image = NSImage(systemSymbolName: "xmark", accessibilityDescription: orisUI("关闭"))
    close.setAccessibilityLabel(orisUI("关闭"))
    close.isBordered = false
    close.target = self
    close.action = #selector(closeAction)
    choices.addItems(withTitles: ["5 分钟后", "10 分钟后", "30 分钟后", "自定义"].map { orisUI($0) })
    choices.target = self
    choices.action = #selector(updatePicker)
    for child in [source, notice, scroll, close, later, skip, handled, choices, confirm, cancel] as [NSView] {
      addSubview(child)
    }
    ring.strokeColor = OrisCaptionColors.accent.cgColor
    ring.fillColor = nil
    ring.lineWidth = 2
    ring.strokeEnd = 0
    close.wantsLayer = true
    close.layer?.addSublayer(ring)
    let top: CGFloat = notice.stringValue.isEmpty ? 38 : 56
    frame.size.height = top + min(bodyHeight, 260, max(50, maxHeight - top - 54)) + 50
    cancelEditing()
  }
  required init?(coder: NSCoder) { nil }

  override func layout() {
    super.layout()
    let w = bounds.width
    source.frame = NSRect(x: 16, y: 12, width: w - 65, height: 18)
    notice.frame = NSRect(x: 16, y: 33, width: w - 32, height: 17)
    close.frame = NSRect(x: w - 40, y: 8, width: 28, height: 28)
    ring.frame = close.bounds
    ring.path = CGPath(ellipseIn: close.bounds.insetBy(dx: 2.5, dy: 2.5), transform: nil)
    let top: CGFloat = notice.stringValue.isEmpty ? 38 : 56
    scroll.frame = NSRect(x: 16, y: top, width: w - 32, height: bounds.height - top - 50)
    let y = bounds.height - 38
    later.frame = NSRect(x: 14, y: y, width: 112, height: 26)
    handled.frame = NSRect(x: w - 93, y: y, width: 78, height: 26)
    skip.frame = NSRect(x: w - 166, y: y, width: 69, height: 26)
    choices.frame = NSRect(x: 14, y: y, width: 102, height: 26)
    cancel.frame = NSRect(x: w - 137, y: y, width: 59, height: 26)
    confirm.frame = NSRect(x: w - 76, y: y, width: 60, height: 26)
  }

  func finish() {
    if finishedAt == nil {
      finishedAt = ProcessInfo.processInfo.systemUptime
      lastTick = finishedAt!
    }
  }

  func tick() -> Bool {
    let now = ProcessInfo.processInfo.systemUptime
    let age = now - born
    let reduce = NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
    let step = min(0.042, 3.0 / Double(max(1, glyphs.count)))
    let elapsed = reduce ? 100 : age
    let end = min(glyphs.count, Int(elapsed / step) + 1)
    if first < end, let storage = body.textStorage {
      storage.beginEditing()
      for i in first..<end {
        let alpha = min(1, max(0, (elapsed - Double(i) * step) / 0.19))
        storage.addAttribute(.foregroundColor, value: OrisCaptionColors.foreground.withAlphaComponent(alpha), range: glyphs[i])
        if alpha >= 1 { first = i + 1 }
      }
      storage.endEditing()
    }
    if let window {
      if fadeStarted == nil { fadeStarted = now }
      let fade = min(1, (now - (fadeStarted ?? now)) / (reduce ? 0.22 : 0.48))
      window.alphaValue = fade * fade * (3 - 2 * fade)
      if window.frame.contains(NSEvent.mouseLocation) { pinned = true }
    }
    if payload.subtitle_only && payload.duration_ms > 0 && age * 1000 >= Double(payload.duration_ms) {
      finish()
    }
    if finishedAt != nil {
      if !pinned && !editing { remaining -= max(0, now - lastTick) }
      CATransaction.begin()
      CATransaction.setDisableActions(true)
      ring.strokeEnd = pinned ? 0 : CGFloat(max(0, remaining / 5))
      CATransaction.commit()
    }
    lastTick = now
    return remaining > 0
  }

  @objc private func skipAction() { onAction?("skip", payload.id) }
  @objc private func handledAction() { onAction?("handled", payload.id) }
  @objc private func closeAction() { onAction?("close", payload.id) }
  @objc private func chooseTime() {
    editing = true
    (window as? OrisCaptionPanel)?.editing = true
    updatePicker()
  }
  @objc private func cancelEditing() {
    editing = false
    (window as? OrisCaptionPanel)?.editing = false
    updatePicker()
  }
  @objc private func updatePicker() {
    for button in [skip, handled, later] { button.isHidden = editing }
    choices.isHidden = !editing
    confirm.isHidden = !editing
    cancel.isHidden = !editing
  }
  @objc private func schedule() {
    let selection = choices.indexOfSelectedItem
    if selection == 3 { onAction?("choose-reminder-time", payload.id); return }
    let time = Date().addingTimeInterval([300.0, 600, 1800][selection])
    guard time > Date() else { NSSound.beep(); return }
    onAction?("remind:\(Int64(time.timeIntervalSince1970 * 1000))", payload.id)
  }
}

final class OrisCaptionHud {
  static let shared = OrisCaptionHud()
  private var panel: OrisCaptionPanel?
  private var view: OrisCaptionView?
  private var dismissTimer: Timer?
  private var actionCallback: (@convention(c) (UnsafePointer<CChar>?, UnsafePointer<CChar>?) -> Void)?

  func setActionCallback(_ callback: (@convention(c) (UnsafePointer<CChar>?, UnsafePointer<CChar>?) -> Void)?) {
    actionCallback = callback
  }

  func present(_ payload: OrisCaptionPayload) {
    guard !orisCameraSessionBlocked() else { hide(); return }
    dismissTimer?.invalidate()
    let screen = NSScreen.screens.first { $0.frame.contains(NSEvent.mouseLocation) } ?? NSScreen.main
    let area = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
    let content = OrisCaptionView(payload, width: min(520, area.width - 32), maxHeight: area.height - 64)
    let frame = NSRect(x: area.midX - content.frame.width / 2, y: area.maxY - content.frame.height - 16,
                       width: content.frame.width, height: content.frame.height)
    let panel = self.panel ?? OrisCaptionPanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel],
                                               backing: .buffered, defer: false)
    self.panel = panel
    panel.editing = false
    panel.level = .floating
    panel.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
    panel.isOpaque = false
    panel.backgroundColor = .clear
    panel.hasShadow = true
    panel.hidesOnDeactivate = false
    content.onAction = { [weak self] action, id in
      self?.emitAction(action, id: id)
      self?.hide()
    }
    panel.setFrame(frame, display: false)
    panel.contentView = content
    view = content
    panel.alphaValue = 0
    panel.orderFrontRegardless()
    let timer = Timer(timeInterval: 1.0 / 30, repeats: true) { [weak self, weak content] _ in
      guard let self, let content, self.view === content else { return }
      if !content.tick() { self.hide() }
    }
    RunLoop.main.add(timer, forMode: .common)
    dismissTimer = timer
  }

  func finish(id: String) {
    guard view?.payload.id == id else { return }
    view?.finish()
  }

  private func emitAction(_ action: String, id: String) {
    guard let callback = actionCallback else { return }
    action.withCString { actionPtr in
      id.withCString { idPtr in
        callback(actionPtr, idPtr)
      }
    }
  }

  func hide() {
    dismissTimer?.invalidate()
    dismissTimer = nil
    panel?.orderOut(nil)
    view = nil
  }
}

func orisCaptionHide() {
  DispatchQueue.main.async {
    OrisCaptionHud.shared.hide()
  }
}

@_cdecl("oris_caption_present")
public func orisCaptionPresent(_ raw: UnsafePointer<CChar>?) -> Int32 {
  guard let raw,
    let data = String(cString: raw).data(using: .utf8),
    let payload = try? JSONDecoder().decode(OrisCaptionPayload.self, from: data)
  else { return 0 }
  DispatchQueue.main.async {
    OrisCaptionHud.shared.present(payload)
  }
  return 1
}

@_cdecl("oris_caption_hide")
public func orisCaptionHideC() {
  orisCaptionHide()
}

@_cdecl("oris_caption_set_action_callback")
public func orisCaptionSetActionCallback(
  _ callback: (@convention(c) (UnsafePointer<CChar>?, UnsafePointer<CChar>?) -> Void)?
) {
  DispatchQueue.main.async {
    OrisCaptionHud.shared.setActionCallback(callback)
  }
}


@_cdecl("oris_caption_finished")
public func orisCaptionFinished(_ raw: UnsafePointer<CChar>?) {
  guard let raw else { return }
  let id = String(cString: raw)
  DispatchQueue.main.async { OrisCaptionHud.shared.finish(id: id) }
}
