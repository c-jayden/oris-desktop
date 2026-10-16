// A non-activating native panel. Codes live only in memory and are never logged.
import AppKit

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
    init(code: String, clipboard: OrisCodeClipboard) { self.code = code; self.clipboard = clipboard }
    @discardableResult func copy(automatic: Bool) -> Bool {
        copied = !code.isEmpty && clipboard.write(code)
        status = copied ? (automatic ? "已自动复制到剪贴板" : "已复制到剪贴板") : "未能写入剪贴板，请点击重试复制"
        return copied
    }
    func clear() { code = ""; status = ""; copied = false }
}
enum OrisCodeAlertLayout {
    static func frame(in workArea: NSRect, preferredHeight: CGFloat = 218) -> NSRect {
        let margin: CGFloat = 16
        let width = min(360, max(0, workArea.width - margin * 2))
        let height = min(preferredHeight, max(0, workArea.height - margin * 2))
        return NSRect(x: workArea.maxX - width - margin, y: workArea.maxY - height - margin, width: width, height: height)
    }
}
final class OrisCodePanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}
final class OrisCodeAlertView: NSView {
    let model: OrisCodeCopyState
    let codeLabel: NSTextField
    let statusLabel = NSTextField(wrappingLabelWithString: "")
    let countLabel = NSTextField(labelWithString: "")
    let copyButton = NSButton(title: "复制验证码", target: nil, action: nil)
    var onClose: (() -> Void)?
    var mayCopy: (() -> Bool)?
    init(alert: OrisCodeAlert, clipboard: OrisCodeClipboard) {
        model = OrisCodeCopyState(code: alert.code, clipboard: clipboard)
        codeLabel = NSTextField(labelWithString: alert.code)
        super.init(frame: NSRect(x: 0, y: 0, width: 360, height: 218))
        wantsLayer = true
        layer?.backgroundColor = NSColor(srgbRed: 0.15, green: 0.14, blue: 0.17, alpha: 1).cgColor
        layer?.cornerRadius = 14
        layer?.borderWidth = 1
        layer?.borderColor = NSColor(srgbRed: 0.30, green: 0.27, blue: 0.34, alpha: 1).cgColor
        appearance = NSAppearance(named: .darkAqua)
        let source = NSTextField(wrappingLabelWithString: alert.source.isEmpty ? "新邮件验证码" : "\(alert.source) · 验证码")
        source.font = .systemFont(ofSize: 13, weight: .semibold)
        source.maximumNumberOfLines = 2
        source.textColor = .labelColor
        let close = NSButton(image: NSImage(systemSymbolName: "xmark", accessibilityDescription: "关闭")!, target: self, action: #selector(closeClicked))
        close.isBordered = false
        close.toolTip = "关闭"
        close.setAccessibilityLabel("关闭验证码提醒")
        close.widthAnchor.constraint(equalToConstant: 24).isActive = true
        close.heightAnchor.constraint(equalToConstant: 24).isActive = true
        let header = NSStackView(views: [source, close])
        header.orientation = .horizontal; header.alignment = .top; header.spacing = 8
        source.widthAnchor.constraint(equalTo: header.widthAnchor, constant: -32).isActive = true
        source.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let subject = NSTextField(labelWithString: alert.subject)
        subject.font = .systemFont(ofSize: 12)
        subject.textColor = .secondaryLabelColor
        subject.lineBreakMode = .byTruncatingTail
        codeLabel.font = .monospacedSystemFont(ofSize: 32, weight: .semibold)
        codeLabel.textColor = NSColor(srgbRed: 0.79, green: 0.71, blue: 0.94, alpha: 1)
        codeLabel.setAccessibilityLabel("验证码")
        copyButton.bezelStyle = .rounded
        copyButton.bezelColor = NSColor(srgbRed: 0.43, green: 0.32, blue: 0.63, alpha: 1)
        copyButton.target = self; copyButton.action = #selector(copyClicked)
        copyButton.setAccessibilityLabel("复制验证码")
        countLabel.font = .systemFont(ofSize: 11)
        countLabel.textColor = .secondaryLabelColor
        let actions = NSStackView(views: [copyButton, countLabel])
        actions.orientation = .horizontal; actions.spacing = 12; actions.alignment = .centerY
        statusLabel.font = .systemFont(ofSize: 12)
        statusLabel.maximumNumberOfLines = 2
        statusLabel.textColor = .secondaryLabelColor
        let stack = NSStackView(views: [header, subject, codeLabel, actions, statusLabel])
        stack.orientation = .vertical; stack.alignment = .leading; stack.spacing = 8
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 16),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -16),
            stack.topAnchor.constraint(equalTo: topAnchor, constant: 14),
            stack.bottomAnchor.constraint(lessThanOrEqualTo: bottomAnchor, constant: -14),
            header.widthAnchor.constraint(equalTo: stack.widthAnchor),
            subject.widthAnchor.constraint(equalTo: stack.widthAnchor),
            statusLabel.widthAnchor.constraint(equalTo: stack.widthAnchor)
        ])
    }
    var fittedHeight: CGFloat {
        layoutSubtreeIfNeeded()
        return min(218, max(176, ceil(subviews.first?.fittingSize.height ?? 190) + 28))
    }
    required init?(coder: NSCoder) { nil }
    @discardableResult func copyCode(automatic: Bool) -> Bool {
        guard mayCopy?() != false else { return false }
        let result = model.copy(automatic: automatic)
        statusLabel.stringValue = model.status
        statusLabel.textColor = result ? .secondaryLabelColor : .systemRed
        statusLabel.setAccessibilityValue(model.status)
        copyButton.title = result ? "复制验证码" : "重试复制"
        return result
    }
    @objc private func copyClicked() { _ = copyCode(automatic: false) }
    @objc private func closeClicked() { onClose?() }
    func clear() { model.clear(); codeLabel.stringValue = ""; statusLabel.stringValue = "" }
}
final class OrisCodeAlerts {
    static let shared = OrisCodeAlerts()
    private let clipboard: OrisCodeClipboard
    private let blocked: () -> Bool
    private let now: () -> Int64
    private let showWindows: Bool
    private var pending: [OrisCodeAlert] = []
    private var seen = Set<String>()
    private var current: OrisCodeAlert?
    private var timer: Timer?
    private var screenObserver: NSObjectProtocol?
    private(set) var panel: OrisCodePanel?
    private(set) var view: OrisCodeAlertView?
    var pendingCount: Int { pending.count }
    var currentID: String? { current?.id }
    init(clipboard: OrisCodeClipboard = OrisSystemCodeClipboard(), blocked: @escaping () -> Bool = { orisCameraSessionBlocked() }, now: @escaping () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000) }, showWindows: Bool = true, automaticallyTick: Bool = true) {
        self.clipboard = clipboard; self.blocked = blocked; self.now = now; self.showWindows = showWindows
        screenObserver = NotificationCenter.default.addObserver(forName: NSApplication.didChangeScreenParametersNotification, object: nil, queue: .main) { [weak self] _ in self?.reposition() }
        if automaticallyTick {
            timer = Timer.scheduledTimer(withTimeInterval: 0.5, repeats: true) { [weak self] _ in self?.pulse() }
        }
    }
    @discardableResult func enqueue(_ alert: OrisCodeAlert) -> Bool {
        guard Thread.isMainThread, !blocked(), alert.expires_at > now(), alert.expires_at <= now() + 301_000, !seen.contains(alert.id), (4...10).contains(alert.code.utf8.count), alert.code.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) }) else { return false }
        seen.insert(alert.id)
        pending.append(alert)
        if current == nil { showNext() } else { updateCount() }
        return true
    }
    private func reposition() {
        guard let panel else { return }
        let screen = NSScreen.screens.first(where: { $0.visibleFrame.contains(NSPoint(x: panel.frame.midX, y: panel.frame.midY)) }) ?? NSScreen.main
        if let screen { panel.setFrame(OrisCodeAlertLayout.frame(in: screen.visibleFrame, preferredHeight: view?.fittedHeight ?? 218), display: true) }
    }
    deinit { timer?.invalidate(); if let screenObserver { NotificationCenter.default.removeObserver(screenObserver) } }
    private func updateCount() { view?.countLabel.stringValue = pending.isEmpty ? "" : "还有 \(pending.count) 条新提醒" }
    private func showNext() {
        guard !blocked() else { block(); return }
        while !pending.isEmpty {
            let next = pending.removeFirst()
            guard next.expires_at > now() else { continue }
            current = next
            let nextView = OrisCodeAlertView(alert: next, clipboard: clipboard)
            nextView.onClose = { [weak self] in self?.dismiss() }
            nextView.mayCopy = { [weak self] in guard let self else { return false }; return !self.blocked() && (self.current?.expires_at ?? 0) > self.now() }
            view = nextView
            let screen = NSScreen.screens.first(where: { $0.visibleFrame.contains(NSEvent.mouseLocation) }) ?? NSScreen.main
            let frame = OrisCodeAlertLayout.frame(in: screen?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1280, height: 720), preferredHeight: nextView.fittedHeight)
            let window = OrisCodePanel(contentRect: frame, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
            window.isReleasedWhenClosed = false; window.hidesOnDeactivate = false
            window.level = .floating; window.collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary]
            window.isOpaque = false; window.backgroundColor = .clear; window.hasShadow = true
            window.sharingType = .none
            window.contentView = nextView
            panel = window
            updateCount()
            guard !blocked() else { block(); return }
            guard next.expires_at > now() else { dismiss(); return }
            _ = nextView.copyCode(automatic: true)
            guard !blocked() else { block(); return }
            guard next.expires_at > now() else { dismiss(); return }
            if showWindows { window.orderFrontRegardless() }
            return
        }
    }
    func dismiss() {
        view?.clear(); panel?.orderOut(nil); panel?.contentView = nil
        view = nil; panel = nil; current = nil
        showNext()
    }
    func block() {
        pending.removeAll(); view?.clear(); panel?.orderOut(nil); panel?.contentView = nil
        view = nil; panel = nil; current = nil
    }
    func pulse() {
        if blocked() { block(); return }
        pending.removeAll(where: { $0.expires_at <= now() })
        if let current, current.expires_at <= now() { dismiss() } else { updateCount() }
    }
}
func orisCodeAlertsBlocked() {
    if Thread.isMainThread { OrisCodeAlerts.shared.block() }
    else { DispatchQueue.main.async { OrisCodeAlerts.shared.block() } }
}
@_cdecl("oris_code_alert_present")
public func orisCodeAlertPresent(_ payload: UnsafePointer<CChar>?) -> Int32 {
    guard Thread.isMainThread, let payload, let data = String(validatingUTF8: payload)?.data(using: .utf8), let alert = try? JSONDecoder().decode(OrisCodeAlert.self, from: data) else { return 0 }
    return OrisCodeAlerts.shared.enqueue(alert) ? 1 : 0
}
