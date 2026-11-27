// A non-activating native panel. Codes live only in memory and are never logged.
import AppKit

// Rust supplies this subset from the shared application catalog after settings load.
private var orisUICopy: [String: String] = [:]
func orisUI(_ key: String, _ arguments: [String] = []) -> String {
  let template = orisUICopy[key] ?? key
  // Resolve placeholders without interpreting placeholders inside user values.
  let expression = try! NSRegularExpression(pattern: #"\{([0-9]+)\}"#)
  let matches = expression.matches(
    in: template, range: NSRange(template.startIndex..., in: template))
  var output = template
  for match in matches.reversed() {
    guard let numberRange = Range(match.range(at: 1), in: template),
      let index = Int(template[numberRange]), arguments.indices.contains(index),
      let range = Range(match.range, in: output)
    else { continue }
    output.replaceSubrange(range, with: arguments[index])
  }
  return output
}
weak var orisScriptPanel: NSOpenPanel?
@_cdecl("oris_ui_set_language")
public func orisUISetLanguage(_ pointer: UnsafePointer<CChar>?) {
  guard let pointer, let data = String(cString: pointer).data(using: .utf8),
    let payload = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
    let strings = payload["strings"] as? [String: String]
  else { return }
  DispatchQueue.main.async {
    orisUICopy = strings
    orisScriptPanel?.title = orisUI("选择要运行的脚本或程序")
    orisScriptPanel?.prompt = orisUI("选择")
    OrisCodeAlerts.shared.refreshLanguage()
  }
}

protocol OrisCodeClipboard { func write(_ value: String) -> Bool }
final class OrisSystemCodeClipboard: OrisCodeClipboard {
  func write(_ value: String) -> Bool {
    let pasteboard = NSPasteboard.general
    pasteboard.clearContents()
    return pasteboard.setString(value, forType: .string)
  }
}
struct OrisCodeAlert: Decodable {
  let id: String
  let source: String
  let subject: String
  let code: String
  let expires_at: Int64
}
final class OrisCodeCopyState {
  private var code: String
  private let clipboard: OrisCodeClipboard
  private(set) var status = ""
  private(set) var copied = false
  init(code: String, clipboard: OrisCodeClipboard) {
    self.code = code
    self.clipboard = clipboard
  }
  @discardableResult func copy(automatic: Bool) -> Bool {
    copied = !code.isEmpty && clipboard.write(code)
    status = orisUI(copied ? "已复制到剪贴板" : "复制失败，请重试")
    return copied
  }
  func refreshLanguage() { if !status.isEmpty { status = orisUI(copied ? "已复制到剪贴板" : "复制失败，请重试") } }
  func clear() {
    code = ""
    status = ""
    copied = false
  }
}
enum OrisCodeAlertLayout {
  static func frame(in workArea: NSRect, preferredHeight: CGFloat = 192) -> NSRect {
    let margin: CGFloat = 16
    let width = min(384, max(0, workArea.width - margin * 2))
    let height = min(preferredHeight, max(0, workArea.height - margin * 2))
    return NSRect(
      x: workArea.maxX - width - margin, y: workArea.maxY - height - margin, width: width,
      height: height)
  }
}
final class OrisCodePanel: NSPanel {
  override var canBecomeKey: Bool { false }
  override var canBecomeMain: Bool { false }
}
enum OrisCodeAlertAssets {
  // This is the existing ORIS pixel ring, packaged without a replacement mark.
  static var logo: NSImage? {
    Bundle.main.url(forResource: "code-alert-mark", withExtension: "png").flatMap {
      NSImage(contentsOf: $0)
    }
  }
}
private enum OrisCodeColors {
  static let background = NSColor(srgbRed: 0.14, green: 0.135, blue: 0.16, alpha: 1)
  static let border = NSColor(srgbRed: 0.35, green: 0.32, blue: 0.40, alpha: 1)
  static let foreground = NSColor(srgbRed: 0.94, green: 0.92, blue: 0.97, alpha: 1)
  static let secondary = NSColor(srgbRed: 0.73, green: 0.70, blue: 0.79, alpha: 1)
  static let purple = NSColor(srgbRed: 0.82, green: 0.68, blue: 0.97, alpha: 1)
  static let ink = NSColor(srgbRed: 0.13, green: 0.08, blue: 0.19, alpha: 1)
  static let success = NSColor(srgbRed: 0.49, green: 0.89, blue: 0.64, alpha: 1)
  static let failure = NSColor(srgbRed: 1.0, green: 0.61, blue: 0.63, alpha: 1)
}
final class OrisCodeCopyButton: NSButton {
  private var hovered = false
  private var hoverArea: NSTrackingArea?
  override func updateTrackingAreas() {
    super.updateTrackingAreas()
    if let hoverArea { removeTrackingArea(hoverArea) }
    let area = NSTrackingArea(
      rect: bounds, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self)
    addTrackingArea(area)
    hoverArea = area
  }
  override func mouseEntered(with event: NSEvent) {
    hovered = true
    needsDisplay = true
  }
  override func mouseExited(with event: NSEvent) {
    hovered = false
    needsDisplay = true
  }
  override func draw(_ dirtyRect: NSRect) {
    let base = OrisCodeColors.purple
    let fill =
      isHighlighted
      ? base.blended(withFraction: 0.16, of: OrisCodeColors.ink)!
      : hovered ? base.blended(withFraction: 0.08, of: .white)! : base
    fill.setFill()
    NSBezierPath(roundedRect: bounds, xRadius: 9, yRadius: 9).fill()
    let attributes: [NSAttributedString.Key: Any] = [
      .font: NSFont.systemFont(ofSize: 13, weight: .medium), .foregroundColor: OrisCodeColors.ink,
    ]
    let size = (title as NSString).size(withAttributes: attributes)
    let start = (bounds.width - 15 - 7 - size.width) / 2
    let icon = NSBezierPath(
      roundedRect: NSRect(x: start + 4, y: bounds.midY - 3, width: 10, height: 11), xRadius: 2,
      yRadius: 2)
    icon.lineWidth = 1.5
    OrisCodeColors.ink.setStroke()
    icon.stroke()
    let rear = NSBezierPath()
    rear.move(to: NSPoint(x: start + 1, y: bounds.midY + 5))
    rear.line(to: NSPoint(x: start + 1, y: bounds.midY - 6))
    rear.curve(
      to: NSPoint(x: start + 3, y: bounds.midY - 8),
      controlPoint1: NSPoint(x: start + 1, y: bounds.midY - 8),
      controlPoint2: NSPoint(x: start + 2, y: bounds.midY - 8))
    rear.line(to: NSPoint(x: start + 10, y: bounds.midY - 8))
    rear.lineWidth = 1.5
    rear.lineCapStyle = .round
    rear.stroke()
    (title as NSString).draw(
      at: NSPoint(x: start + 22, y: bounds.midY - size.height / 2), withAttributes: attributes)
  }
}
final class OrisCodeAlertView: NSView {
  let model: OrisCodeCopyState
  let codeLabel: NSTextField
  let statusLabel = NSTextField(labelWithString: "")
  let countLabel = NSTextField(labelWithString: "")
  let copyButton = OrisCodeCopyButton(title: orisUI("复制"), target: nil, action: nil)
  let sourceLabel: NSTextField
  let purposeLabel: NSTextField
  private let originalSource: String
  private let originalSubject: String
  private let isServiceMessage: Bool
  private var pendingCount = 0
  let logoView = NSImageView()
  let statusIcon = NSImageView()
  let closeButton = NSButton(
    image: NSImage(systemSymbolName: "xmark", accessibilityDescription: orisUI("关闭"))!, target: nil,
    action: nil)
  var onClose: (() -> Void)?
  var mayCopy: (() -> Bool)?
  override var isFlipped: Bool { true }
  init(
    alert: OrisCodeAlert, clipboard: OrisCodeClipboard, logo: NSImage? = OrisCodeAlertAssets.logo
  ) {
    originalSource = alert.source
    originalSubject = alert.subject
    isServiceMessage = alert.id.hasPrefix("sms:")
    model = OrisCodeCopyState(code: alert.code, clipboard: clipboard)
    codeLabel = NSTextField(labelWithString: alert.code)
    sourceLabel = NSTextField(
      labelWithString: orisUI("来自 {0} · 验证码", [alert.source.isEmpty ? orisUI("邮件") : alert.source]))
    purposeLabel = NSTextField(
      wrappingLabelWithString: isServiceMessage
        ? orisUI("登录或身份验证") : (alert.subject.isEmpty ? orisUI("身份验证") : alert.subject))
    super.init(frame: NSRect(x: 0, y: 0, width: 384, height: 192))
    wantsLayer = true
    layer?.backgroundColor = OrisCodeColors.background.cgColor
    layer?.cornerRadius = 12
    layer?.borderWidth = 1
    layer?.borderColor = OrisCodeColors.border.cgColor
    appearance = NSAppearance(named: .darkAqua)
    logoView.image = logo
    logoView.imageScaling = .scaleProportionallyUpOrDown
    logoView.setAccessibilityElement(false)
    sourceLabel.font = .systemFont(ofSize: 13, weight: .medium)
    sourceLabel.textColor = OrisCodeColors.foreground
    sourceLabel.maximumNumberOfLines = 1
    sourceLabel.lineBreakMode = .byTruncatingMiddle
    sourceLabel.toolTip = sourceLabel.stringValue
    closeButton.isBordered = false
    closeButton.contentTintColor = OrisCodeColors.secondary
    closeButton.target = self
    closeButton.action = #selector(closeClicked)
    closeButton.toolTip = orisUI("关闭")
    closeButton.setAccessibilityLabel(orisUI("关闭验证码提醒"))
    purposeLabel.font = .systemFont(ofSize: 14, weight: .medium)
    purposeLabel.textColor = OrisCodeColors.secondary
    purposeLabel.alignment = .center
    purposeLabel.maximumNumberOfLines = 2
    purposeLabel.lineBreakMode = .byWordWrapping
    purposeLabel.toolTip = purposeLabel.stringValue
    codeLabel.setAccessibilityLabel(orisUI("验证码"))
    copyButton.isBordered = false
    copyButton.focusRingType = .exterior
    copyButton.target = self
    copyButton.action = #selector(copyClicked)
    copyButton.setAccessibilityLabel(orisUI("复制验证码"))
    statusLabel.font = .systemFont(ofSize: 13)
    statusLabel.textColor = OrisCodeColors.secondary
    statusIcon.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: 18, weight: .regular)
    statusIcon.imageScaling = .scaleProportionallyUpOrDown
    statusIcon.setAccessibilityElement(false)
    countLabel.font = .systemFont(ofSize: 11)
    countLabel.textColor = OrisCodeColors.secondary
    countLabel.alignment = .center
    countLabel.isHidden = true
    for child in [
      logoView, sourceLabel, closeButton, purposeLabel, codeLabel, copyButton, statusIcon,
      statusLabel, countLabel,
    ] { addSubview(child) }
  }
  private func textHeight(_ label: NSTextField, width: CGFloat, minimum: CGFloat, maximum: CGFloat)
    -> CGFloat
  {
    let rect = (label.stringValue as NSString).boundingRect(
      with: NSSize(width: max(1, width - 4), height: 100),
      options: [.usesLineFragmentOrigin, .usesFontLeading], attributes: [.font: label.font!])
    return min(maximum, max(minimum, ceil(rect.height) + 2))
  }
  private var contentWidth: CGFloat { max(1, bounds.width - 36) }
  private var headerHeight: CGFloat { 28 }
  private var purposeHeight: CGFloat {
    textHeight(purposeLabel, width: contentWidth, minimum: 20, maximum: 40)
  }
  var fittedHeight: CGFloat {
    16 + headerHeight + 18 + purposeHeight + 10 + 48 + 14 + 20 + 18 + (countLabel.isHidden ? 0 : 22)
  }
  override func layout() {
    super.layout()
    let width = contentWidth
    logoView.frame = NSRect(x: 18, y: 18, width: 24, height: 24)
    sourceLabel.frame = NSRect(x: 52, y: 22, width: width - 66, height: 18)
    closeButton.frame = NSRect(x: bounds.width - 42, y: 18, width: 24, height: 24)
    let purposeY = 16 + headerHeight + 18
    purposeLabel.frame = NSRect(x: 18, y: purposeY, width: width, height: purposeHeight)
    let rowY = purposeY + purposeHeight + 10
    let buttonWidth = max(
      76,
      ceil(
        (copyButton.title as NSString).size(withAttributes: [
          .font: NSFont.systemFont(ofSize: 13, weight: .medium)
        ]).width) + 44)
    let available = max(1, width - buttonWidth - 16)
    var fontSize: CGFloat = 40
    var attributes: [NSAttributedString.Key: Any] = [:]
    var codeSize = NSSize.zero
    repeat {
      attributes = [
        .font: NSFont.monospacedSystemFont(ofSize: fontSize, weight: .medium),
        .foregroundColor: OrisCodeColors.purple, .kern: 2,
      ]
      codeSize = (codeLabel.stringValue as NSString).size(withAttributes: attributes)
      if codeSize.width + 4 <= available { break }
      fontSize -= 1
    } while fontSize > 18
    codeLabel.attributedStringValue = NSAttributedString(
      string: codeLabel.stringValue, attributes: attributes)
    let codeWidth = ceil(codeSize.width) + 4
    let groupWidth = codeWidth + 16 + buttonWidth
    let groupX = (bounds.width - groupWidth) / 2
    codeLabel.frame = NSRect(
      x: groupX, y: rowY + (48 - ceil(codeSize.height)) / 2, width: codeWidth,
      height: ceil(codeSize.height))
    copyButton.frame = NSRect(
      x: groupX + codeWidth + 16, y: rowY + 8, width: buttonWidth, height: 32)
    let statusY = rowY + 48 + 14
    let statusSize = (statusLabel.stringValue as NSString).size(withAttributes: [
      .font: statusLabel.font!
    ])
    let statusWidth = ceil(statusSize.width) + 4
    let statusX = (bounds.width - statusWidth - 26) / 2
    statusIcon.frame = NSRect(x: statusX, y: statusY + 1, width: 18, height: 18)
    statusLabel.frame = NSRect(
      x: statusX + 26, y: statusY + (20 - ceil(statusSize.height)) / 2, width: statusWidth,
      height: ceil(statusSize.height))
    countLabel.frame = NSRect(x: 18, y: statusY + 26, width: width, height: 16)
  }
  required init?(coder: NSCoder) { nil }
  func setPendingCount(_ count: Int) {
    pendingCount = count
    countLabel.stringValue = count == 0 ? "" : orisUI("还有 {0} 条新提醒", [String(count)])
    countLabel.isHidden = count == 0
    needsLayout = true
  }
  @discardableResult func copyCode(automatic: Bool) -> Bool {
    guard mayCopy?() != false else { return false }
    let result = model.copy(automatic: automatic)
    statusLabel.stringValue = model.status
    statusLabel.textColor = result ? OrisCodeColors.secondary : OrisCodeColors.failure
    statusIcon.image = NSImage(
      systemSymbolName: result ? "checkmark.circle" : "exclamationmark.circle",
      accessibilityDescription: nil)
    statusIcon.contentTintColor = result ? OrisCodeColors.success : OrisCodeColors.failure
    statusLabel.setAccessibilityValue(model.status)
    copyButton.title = orisUI(result ? "复制" : "重试复制")
    copyButton.needsDisplay = true
    needsLayout = true
    return result
  }
  func refreshLanguage() {
    sourceLabel.stringValue = orisUI(
      "来自 {0} · 验证码", [originalSource.isEmpty ? orisUI("邮件") : originalSource])
    sourceLabel.toolTip = sourceLabel.stringValue
    purposeLabel.stringValue =
      isServiceMessage
      ? orisUI("登录或身份验证") : (originalSubject.isEmpty ? orisUI("身份验证") : originalSubject)
    purposeLabel.toolTip = purposeLabel.stringValue
    closeButton.toolTip = orisUI("关闭")
    closeButton.setAccessibilityLabel(orisUI("关闭验证码提醒"))
    codeLabel.setAccessibilityLabel(orisUI("验证码"))
    copyButton.setAccessibilityLabel(orisUI("复制验证码"))
    model.refreshLanguage()
    statusLabel.stringValue = model.status
    copyButton.title = orisUI(model.status.isEmpty || model.copied ? "复制" : "重试复制")
    setPendingCount(pendingCount)
    copyButton.needsDisplay = true
    needsLayout = true
  }
  @objc private func copyClicked() { _ = copyCode(automatic: false) }
  @objc private func closeClicked() { onClose?() }
  func clear() {
    model.clear()
    codeLabel.stringValue = ""
    statusLabel.stringValue = ""
    statusIcon.image = nil
  }
}
var orisSmsCodeAllowed = false
private func orisCodeAllowed(_ alert: OrisCodeAlert) -> Bool {
  !alert.id.hasPrefix("sms:") || orisSmsCodeAllowed
}

final class OrisCodeAlerts {
  static let shared = OrisCodeAlerts()
  private let clipboard: OrisCodeClipboard
  private let logo: NSImage?
  private let blocked: () -> Bool
  private let now: () -> Int64
  private let showWindows: Bool
  private let automaticallyTick: Bool
  private var pending: [OrisCodeAlert] = []
  private var seen: [String: Int64] = [:]
  private var current: OrisCodeAlert?
  private var timer: Timer?
  private var screenObserver: NSObjectProtocol?
  private(set) var panel: OrisCodePanel?
  private(set) var view: OrisCodeAlertView?
  var pendingCount: Int { pending.count }
  var currentID: String? { current?.id }
  init(
    clipboard: OrisCodeClipboard = OrisSystemCodeClipboard(),
    blocked: @escaping () -> Bool = { orisCameraSessionBlocked() },
    now: @escaping () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000) },
    showWindows: Bool = true, automaticallyTick: Bool = true,
    logo: NSImage? = OrisCodeAlertAssets.logo
  ) {
    self.clipboard = clipboard
    self.logo = logo
    self.blocked = blocked
    self.now = now
    self.showWindows = showWindows
    self.automaticallyTick = automaticallyTick
    screenObserver = NotificationCenter.default.addObserver(
      forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main
    ) { [weak self] _ in self?.reposition() }
  }
  private func startTimerIfNeeded() {
    guard automaticallyTick, timer == nil, current != nil || !pending.isEmpty else { return }
    timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in
      self?.pulse()
    }
  }
  private func stopTimerIfIdle() {
    guard current == nil && pending.isEmpty else { return }
    timer?.invalidate()
    timer = nil
  }
  private func pruneSeen(_ currentNow: Int64) {
    seen = seen.filter { $0.value > currentNow }
  }
  @discardableResult func enqueue(_ alert: OrisCodeAlert) -> Bool {
    guard Thread.isMainThread else { return false }
    let currentNow = now()
    pruneSeen(currentNow)
    guard !blocked(), orisCodeAllowed(alert), alert.expires_at > currentNow,
      alert.expires_at <= currentNow + 301_000, seen[alert.id] == nil,
      (4...10).contains(alert.code.utf8.count),
      alert.code.utf8.allSatisfy({
        (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0)
      })
    else { return false }
    seen[alert.id] = alert.expires_at
    pending.append(alert)
    if current == nil { showNext() } else { updateCount() }
    startTimerIfNeeded()
    return true
  }
  func refreshLanguage() {
    view?.refreshLanguage()
    reposition()
  }
  private func reposition() {
    guard let panel else { return }
    let screen =
      NSScreen.screens.first(where: {
        $0.visibleFrame.contains(NSPoint(x: panel.frame.midX, y: panel.frame.midY))
      }) ?? NSScreen.main
    if let screen {
      let width = OrisCodeAlertLayout.frame(in: screen.visibleFrame).width
      view?.setFrameSize(NSSize(width: width, height: view?.bounds.height ?? 192))
      panel.setFrame(
        OrisCodeAlertLayout.frame(
          in: screen.visibleFrame, preferredHeight: view?.fittedHeight ?? 192), display: true)
    }
  }
  deinit {
    timer?.invalidate()
    if let screenObserver { NotificationCenter.default.removeObserver(screenObserver) }
  }
  private func updateCount() {
    view?.setPendingCount(pending.count)
    if let panel, let view, panel.frame.height != view.fittedHeight { reposition() }
  }
  private func showNext() {
    guard !blocked() else {
      block()
      return
    }
    while !pending.isEmpty {
      let next = pending.removeFirst()
      guard next.expires_at > now(), orisCodeAllowed(next) else { continue }
      current = next
      let nextView = OrisCodeAlertView(alert: next, clipboard: clipboard, logo: logo)
      nextView.onClose = { [weak self] in self?.dismiss() }
      nextView.mayCopy = { [weak self] in
        guard let self else { return false }
        return !self.blocked() && self.current.map(orisCodeAllowed) == true
          && (self.current?.expires_at ?? 0) > self.now()
      }
      view = nextView
      let screen =
        NSScreen.screens.first(where: { $0.visibleFrame.contains(NSEvent.mouseLocation) })
        ?? NSScreen.main
      let area = screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 720)
      nextView.setFrameSize(
        NSSize(width: OrisCodeAlertLayout.frame(in: area).width, height: nextView.bounds.height))
      let frame = OrisCodeAlertLayout.frame(in: area, preferredHeight: nextView.fittedHeight)
      let window = OrisCodePanel(
        contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered,
        defer: false)
      window.isReleasedWhenClosed = false
      window.hidesOnDeactivate = false
      window.level = .floating
      window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
      window.isOpaque = false
      window.backgroundColor = .clear
      window.hasShadow = true
      window.sharingType = .none
      window.contentView = nextView
      panel = window
      updateCount()
      guard !blocked() else {
        block()
        return
      }
      guard next.expires_at > now() else {
        dismiss()
        return
      }
      _ = nextView.copyCode(automatic: true)
      guard !blocked() else {
        block()
        return
      }
      guard next.expires_at > now() else {
        dismiss()
        return
      }
      if showWindows { window.orderFrontRegardless() }
      return
    }
  }
  func dismiss() {
    view?.clear()
    panel?.orderOut(nil)
    panel?.contentView = nil
    view = nil
    panel = nil
    current = nil
    showNext()
    stopTimerIfIdle()
  }
  func block() {
    pending.removeAll()
    view?.clear()
    panel?.orderOut(nil)
    panel?.contentView = nil
    view = nil
    panel = nil
    current = nil
    stopTimerIfIdle()
  }
  func pulse() {
    let currentNow = now()
    pruneSeen(currentNow)
    if blocked() {
      block()
      return
    }
    pending.removeAll(where: { $0.expires_at <= currentNow || !orisCodeAllowed($0) })
    if let current, current.expires_at <= currentNow || !orisCodeAllowed(current) {
      dismiss()
    } else {
      updateCount()
      stopTimerIfIdle()
    }
  }
}
func orisCodeAlertsBlocked() {
  if Thread.isMainThread {
    OrisCodeAlerts.shared.block()
  } else {
    DispatchQueue.main.async { OrisCodeAlerts.shared.block() }
  }
}
@_cdecl("oris_code_alert_present")
public func orisCodeAlertPresent(_ payload: UnsafePointer<CChar>?) -> Int32 {
  guard Thread.isMainThread, let payload,
    let data = String(validatingUTF8: payload)?.data(using: .utf8),
    let alert = try? JSONDecoder().decode(OrisCodeAlert.self, from: data)
  else { return 0 }
  return OrisCodeAlerts.shared.enqueue(alert) ? 1 : 0
}

@_cdecl("oris_code_alert_set_sms_allowed")
public func orisCodeAlertSetSmsAllowed(_ allowed: Int32) {
  let apply = {
    orisSmsCodeAllowed = allowed != 0
    OrisCodeAlerts.shared.pulse()
  }
  if Thread.isMainThread { apply() } else { DispatchQueue.main.async(execute: apply) }
}
