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
  static let background = NSColor(srgbRed: 0.13, green: 0.125, blue: 0.155, alpha: 0.96)
  static let border = NSColor(srgbRed: 0.36, green: 0.33, blue: 0.42, alpha: 0.9)
  static let foreground = NSColor(srgbRed: 0.95, green: 0.94, blue: 0.98, alpha: 1)
  static let secondary = NSColor(srgbRed: 0.72, green: 0.69, blue: 0.79, alpha: 1)
  static let accent = NSColor(srgbRed: 0.82, green: 0.68, blue: 0.97, alpha: 1)
  static let pillFill = NSColor(srgbRed: 0.24, green: 0.21, blue: 0.30, alpha: 1)
}

private final class OrisCaptionPanel: NSPanel {
  override var canBecomeKey: Bool { false }
  override var canBecomeMain: Bool { false }
}

private final class OrisCaptionView: NSView {
  let payload: OrisCaptionPayload
  let sourceLabel: NSTextField
  let noticeLabel: NSTextField
  let bodyLabel: NSTextField
  let skipButton: NSButton
  let handledButton: NSButton
  let snoozeButton: NSButton
  let closeButton: NSButton
  var onAction: ((String, String) -> Void)?
  var onHoverChange: ((Bool) -> Void)?
  private var trackingAreaRef: NSTrackingArea?

  override var isFlipped: Bool { true }

  init(payload: OrisCaptionPayload) {
    self.payload = payload
    sourceLabel = NSTextField(labelWithString: payload.source.isEmpty ? "ORIS" : payload.source)
    noticeLabel = NSTextField(labelWithString: payload.notice ?? "")
    bodyLabel = NSTextField(wrappingLabelWithString: payload.text)
    skipButton = NSButton(title: orisUI("跳过"), target: nil, action: nil)
    handledButton = NSButton(title: orisUI("已处理"), target: nil, action: nil)
    snoozeButton = NSButton(title: orisUI("延后 10 分钟"), target: nil, action: nil)
    closeButton = NSButton(
      image: NSImage(systemSymbolName: "xmark", accessibilityDescription: orisUI("关闭"))!,
      target: nil,
      action: nil
    )
    super.init(frame: NSRect(x: 0, y: 0, width: 480, height: 120))
    wantsLayer = true
    layer?.backgroundColor = OrisCaptionColors.background.cgColor
    layer?.cornerRadius = 14
    layer?.borderWidth = 1
    layer?.borderColor = OrisCaptionColors.border.cgColor
    appearance = NSAppearance(named: .darkAqua)

    sourceLabel.font = .systemFont(ofSize: 12, weight: .semibold)
    sourceLabel.textColor = OrisCaptionColors.accent
    sourceLabel.maximumNumberOfLines = 1
    sourceLabel.lineBreakMode = .byTruncatingTail

    noticeLabel.font = .systemFont(ofSize: 11, weight: .medium)
    noticeLabel.textColor = OrisCaptionColors.secondary
    noticeLabel.maximumNumberOfLines = 1
    noticeLabel.lineBreakMode = .byTruncatingTail
    noticeLabel.isHidden = (payload.notice ?? "").isEmpty

    bodyLabel.font = .systemFont(ofSize: 14, weight: .regular)
    bodyLabel.textColor = OrisCaptionColors.foreground
    bodyLabel.maximumNumberOfLines = 4
    bodyLabel.lineBreakMode = .byTruncatingTail

    for button in [skipButton, handledButton, snoozeButton] {
      button.bezelStyle = .inline
      button.isBordered = true
      button.font = .systemFont(ofSize: 11, weight: .medium)
      button.target = self
    }
    skipButton.action = #selector(skipClicked)
    handledButton.action = #selector(handledClicked)
    snoozeButton.action = #selector(snoozeClicked)
    snoozeButton.isHidden = !payload.is_reminder

    closeButton.isBordered = false
    closeButton.contentTintColor = OrisCaptionColors.secondary
    closeButton.target = self
    closeButton.action = #selector(closeClicked)
    closeButton.toolTip = orisUI("关闭")

    for child in [
      sourceLabel, noticeLabel, bodyLabel, skipButton, handledButton, snoozeButton, closeButton,
    ] {
      addSubview(child)
    }
  }

  required init?(coder: NSCoder) { nil }

  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let existing = trackingAreaRef {
      removeTrackingArea(existing)
    }
    let area = NSTrackingArea(
      rect: bounds,
      options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
      owner: self
    )
    addTrackingArea(area)
    trackingAreaRef = area
  }

  override func mouseEntered(with event: NSEvent) {
    onHoverChange?(true)
  }

  override func mouseExited(with event: NSEvent) {
    onHoverChange?(false)
  }

  private var contentWidth: CGFloat { max(1, bounds.width - 32) }

  private var bodyHeight: CGFloat {
    let rect = (bodyLabel.stringValue as NSString).boundingRect(
      with: NSSize(width: contentWidth, height: 84),
      options: [.usesLineFragmentOrigin, .usesFontLeading],
      attributes: [.font: bodyLabel.font!]
    )
    return min(84, max(22, ceil(rect.height) + 4))
  }

  var fittedHeight: CGFloat {
    let noticeSpace: CGFloat = noticeLabel.isHidden ? 0 : 18
    return 14 + 18 + noticeSpace + 8 + bodyHeight + 10 + 24 + 12
  }

  override func layout() {
    super.layout()
    let width = contentWidth
    sourceLabel.frame = NSRect(x: 16, y: 14, width: width - 32, height: 18)
    closeButton.frame = NSRect(x: bounds.width - 36, y: 12, width: 22, height: 22)
    var nextY: CGFloat = 34
    if !noticeLabel.isHidden {
      noticeLabel.frame = NSRect(x: 16, y: nextY, width: width, height: 16)
      nextY += 18
    }
    nextY += 6
    let bh = bodyHeight
    bodyLabel.frame = NSRect(x: 16, y: nextY, width: width, height: bh)
    let actionY = nextY + bh + 10
    var actionX: CGFloat = 16
    for button in [skipButton, handledButton, snoozeButton] where !button.isHidden {
      button.sizeToFit()
      let w = max(56, button.frame.width + 10)
      button.frame = NSRect(x: actionX, y: actionY, width: w, height: 22)
      actionX += w + 8
    }
  }

  @objc private func skipClicked() { onAction?("skip", payload.id) }
  @objc private func handledClicked() { onAction?("handled", payload.id) }
  @objc private func snoozeClicked() { onAction?("snooze", payload.id) }
  @objc private func closeClicked() { onAction?("close", payload.id) }
}

final class OrisCaptionHud {
  static let shared = OrisCaptionHud()
  private var panel: OrisCaptionPanel?
  private var view: OrisCaptionView?
  private var dismissTimer: Timer?
  private var hovering = false
  private var remainingSeconds: TimeInterval = 0
  private var actionCallback: (@convention(c) (UnsafePointer<CChar>?, UnsafePointer<CChar>?) -> Void)?

  func setActionCallback(
    _ callback: (@convention(c) (UnsafePointer<CChar>?, UnsafePointer<CChar>?) -> Void)?
  ) {
    actionCallback = callback
  }

  private func activeWorkArea() -> NSRect {
    let mouse = NSEvent.mouseLocation
    let screen =
      NSScreen.screens.first(where: { NSMouseInRect(mouse, $0.frame, false) })
      ?? NSScreen.main
      ?? NSScreen.screens.first
    return screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 800)
  }

  func present(_ payload: OrisCaptionPayload) {
    guard !orisCameraSessionBlocked() else {
      hide()
      return
    }
    dismissTimer?.invalidate()
    dismissTimer = nil
    hovering = false

    let contentView = OrisCaptionView(payload: payload)
    contentView.onAction = { [weak self] action, id in
      self?.emitAction(action, id: id)
      self?.hide()
    }
    contentView.onHoverChange = { [weak self] isHovering in
      self?.handleHover(isHovering)
    }

    let workArea = activeWorkArea()
    let width = min(480, max(280, workArea.width - 32))
    contentView.frame = NSRect(x: 0, y: 0, width: width, height: 120)
    let height = min(contentView.fittedHeight, max(96, workArea.height - 64))
    let frame = NSRect(
      x: workArea.midX - width / 2,
      y: workArea.minY + 34,
      width: width,
      height: height
    )

    let targetPanel: OrisCaptionPanel
    if let existing = panel {
      targetPanel = existing
      targetPanel.setFrame(frame, display: true)
    } else {
      let created = OrisCaptionPanel(
        contentRect: frame,
        styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered,
        defer: false
      )
      created.level = .floating
      created.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
      created.isOpaque = false
      created.backgroundColor = .clear
      created.hasShadow = true
      created.hidesOnDeactivate = false
      panel = created
      targetPanel = created
    }
    contentView.frame = NSRect(origin: .zero, size: frame.size)
    targetPanel.contentView = contentView
    view = contentView
    targetPanel.orderFrontRegardless()

    if payload.duration_ms > 0 {
      remainingSeconds = TimeInterval(payload.duration_ms) / 1000.0
      scheduleTimer()
    } else {
      remainingSeconds = 0
    }
  }

  private func scheduleTimer() {
    dismissTimer?.invalidate()
    dismissTimer = nil
    guard remainingSeconds > 0, !hovering else { return }
    let target = remainingSeconds
    dismissTimer = Timer.scheduledTimer(withTimeInterval: target, repeats: false) { [weak self] _ in
      self?.hide()
    }
  }

  private func handleHover(_ isHovering: Bool) {
    hovering = isHovering
    if isHovering {
      if let fireDate = dismissTimer?.fireDate {
        remainingSeconds = max(1.0, fireDate.timeIntervalSinceNow)
      }
      dismissTimer?.invalidate()
      dismissTimer = nil
    } else if remainingSeconds > 0 {
      scheduleTimer()
    }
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
    remainingSeconds = 0
    hovering = false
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
