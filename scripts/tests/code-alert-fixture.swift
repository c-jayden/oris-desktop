import AppKit

func orisCameraSessionBlocked() -> Bool { false }
final class FakeClipboard: OrisCodeClipboard {
    var succeeds = true
    var writes: [String] = []
    var contents = "Other user clipboard content"
    func write(_ value: String) -> Bool { writes.append(value); if succeeds { contents = value }; return succeeds }
}
@main struct CodeAlertFixture {
    static func main() throws {
        let app = NSApplication.shared
        app.setActivationPolicy(.accessory)
        var now: Int64 = 1_800_000_000_000
        var locked = false
        orisSmsCodeAllowed = true
        let clipboard = FakeClipboard()
        let logo = NSImage(contentsOfFile: "src-tauri/icons/tray-pending/72x72.png")!
        let alerts = OrisCodeAlerts(clipboard: clipboard, blocked: { locked }, now: { now }, showWindows: false, automaticallyTick: false, logo: logo)
        func capture(_ name: String) throws {
            guard let directory = ProcessInfo.processInfo.environment["ORIS_FIXTURE_OUTPUT"], let view = alerts.view else { return }
            view.layoutSubtreeIfNeeded()
            func descendants(_ parent: NSView) -> [NSView] { parent.subviews.flatMap { [$0] + descendants($0) } }
            let close = descendants(view).compactMap { $0 as? NSButton }.first { $0.toolTip == orisUI("关闭") }!
            let closeRect = view.convert(close.bounds, from: close)
            assert(closeRect.maxX >= view.bounds.maxX - 20 && closeRect.maxX <= view.bounds.maxX - 12)
            assert(view.logoView.image != nil)
            for child in [view.logoView, view.sourceLabel, view.purposeLabel, view.codeLabel, view.copyButton, view.statusIcon, view.statusLabel] {
                assert(view.bounds.contains(child.frame), "Clipped alert content")
            }
            assert(view.codeLabel.frame.maxX + 15 <= view.copyButton.frame.minX)
            assert(abs((view.codeLabel.frame.minX + view.copyButton.frame.maxX) / 2 - view.bounds.midX) < 1)
            assert(view.closeButton.frame.minX >= view.sourceLabel.frame.maxX + 7)
            if let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) {
                view.cacheDisplay(in: view.bounds, to: bitmap)
                if let png = bitmap.representation(using: .png, properties: [:]) {
                    try FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
                    try png.write(to: URL(fileURLWithPath: directory).appendingPathComponent(name))
                }
            }
        }
        let fallback = OrisCodeAlert(id: "synthetic-one", source: "示例账户服务", subject: "登录验证 · 合成样本", code: "482916", expires_at: now + 60_000)
        let first: OrisCodeAlert
        if let path = ProcessInfo.processInfo.environment["ORIS_CODE_FIXTURE_INPUT"] {
            let data = try Data(contentsOf: URL(fileURLWithPath: path))
            first = try JSONDecoder().decode(OrisCodeAlert.self, from: data)
            if let object = try JSONSerialization.jsonObject(with: data) as? [String: Any], let timestamp = object["fixture_now"] as? NSNumber { now = timestamp.int64Value }
        } else { first = fallback }
        clipboard.succeeds = false
        assert(alerts.enqueue(first))
        assert(alerts.view?.model.copied == false)
        assert(alerts.view?.statusLabel.stringValue == "复制失败，请重试")
        try capture("native-code-alert-copy-failure.png")
        assert(alerts.panel?.canBecomeKey == false && alerts.panel?.canBecomeMain == false)
        assert(alerts.panel?.sharingType == NSWindow.SharingType.none)
        clipboard.succeeds = true
        alerts.view?.copyButton.performClick(nil)
        assert(alerts.view?.model.copied == true)
        assert(alerts.view?.statusLabel.stringValue == "已复制到剪贴板")
        try capture("native-code-alert-verified-retry.png")
        assert(!alerts.enqueue(first))
        assert(clipboard.writes.count == 2)
        clipboard.contents = "User copied something else"
        alerts.pulse()
        assert(clipboard.contents == "User copied something else")
        assert(alerts.view?.copyCode(automatic: false) == true)
        assert(clipboard.contents == first.code)
        let writesBeforeQueue = clipboard.writes.count
        let second = OrisCodeAlert(id: "synthetic-two", source: "另一个示例来源", subject: "确认操作 · 合成样本", code: "739104", expires_at: now + 50_000)
        assert(alerts.enqueue(second) && alerts.pendingCount == 1)
        assert(clipboard.writes.count == writesBeforeQueue)
        try capture("native-code-alert-pending.png")
        assert(alerts.panel!.frame.height > 192)
        alerts.view?.closeButton.performClick(nil)
        assert(alerts.currentID == "synthetic-two")
        assert(alerts.view?.statusLabel.stringValue == "已复制到剪贴板")
        assert(clipboard.writes.last == "739104")
        try capture("native-code-alert.png")
        alerts.dismiss()
        assert(alerts.currentID == nil && !alerts.enqueue(second))
        let approved = OrisCodeAlert(id: "approved-design", source: "亚马逊", subject: "亚马逊账号登录", code: "671823", expires_at: now + 60_000)
        assert(alerts.enqueue(approved))
        assert(alerts.view!.fittedHeight == 192 && alerts.panel!.frame.width == 384)
        try capture("native-code-alert-approved.png")
        alerts.dismiss()
        for code in ["1429", "A7B8C9D0", "A1B2C3D4E5"] {
            let sample = OrisCodeAlert(id: "length-\(code.count)", source: "账户服务", subject: "登录验证", code: code, expires_at: now + 60_000)
            assert(alerts.enqueue(sample))
            try capture("native-code-alert-length-\(code.count).png")
            alerts.dismiss()
        }
        let empty = OrisCodeAlert(id: "empty-metadata", source: "", subject: "", code: "482916", expires_at: now + 60_000)
        assert(alerts.enqueue(empty))
        try capture("native-code-alert-empty-metadata.png")
        alerts.dismiss()
        let long = OrisCodeAlert(id: "long-source", source: "很长的账户服务来源名称与安全验证中心 <security@long-domain.example.test>", subject: "登录验证与业务操作确认的较长邮件标题 · 合成样本", code: "548291", expires_at: now + 60_000)
        assert(alerts.enqueue(long))
        try capture("native-code-alert-long-source.png")
        alerts.panel!.setContentSize(NSSize(width: 320, height: 240))
        alerts.panel!.setContentSize(NSSize(width: 320, height: alerts.view!.fittedHeight))
        try capture("native-code-alert-narrow.png")
        alerts.dismiss()
        let third = OrisCodeAlert(id: "synthetic-three", source: "示例", subject: "过期测试", code: "231485", expires_at: now + 1000)
        assert(alerts.enqueue(third)); now += 1001; alerts.pulse()
        assert(alerts.currentID == nil)
        let active = OrisCodeAlert(id: "active-before-lock", source: "示例", subject: "锁屏清理测试", code: "329146", expires_at: now + 10_000)
        let queued = OrisCodeAlert(id: "queued-before-lock", source: "示例", subject: "锁屏队列测试", code: "639182", expires_at: now + 10_000)
        assert(alerts.enqueue(active) && alerts.enqueue(queued))
        let previousView = alerts.view!
        let prior = clipboard.writes.count
        locked = true
        assert(!previousView.copyCode(automatic: false))
        alerts.pulse()
        assert(alerts.currentID == nil && alerts.pendingCount == 0)
        assert(previousView.codeLabel.stringValue.isEmpty && previousView.statusLabel.stringValue.isEmpty)
        locked = false; alerts.pulse()
        assert(alerts.currentID == nil && clipboard.writes.count == prior)
        locked = true
        assert(!alerts.enqueue(OrisCodeAlert(id: "locked", source: "示例", subject: "锁屏测试", code: "548219", expires_at: now + 1000)))
        assert(clipboard.writes.count == prior)
        locked = false
        let smsOne = OrisCodeAlert(id: "sms:guard-one", source: "10690000 【合成服务】", subject: "登录验证", code: "583194", expires_at: now + 10_000)
        let smsTwo = OrisCodeAlert(id: "sms:guard-two", source: "Google", subject: "登录验证", code: "793148", expires_at: now + 10_000)
        orisSmsCodeAllowed = true
        assert(alerts.enqueue(smsOne) && alerts.enqueue(smsTwo))
        let smsView = alerts.view!
        let beforeGate = clipboard.writes.count
        orisSmsCodeAllowed = false
        assert(!smsView.copyCode(automatic: false))
        alerts.pulse()
        assert(alerts.currentID == nil && alerts.pendingCount == 0 && clipboard.writes.count == beforeGate)
        assert(!alerts.enqueue(OrisCodeAlert(id: "sms:guard-blocked", source: "合成", subject: "阻止", code: "692814", expires_at: now + 10_000)))
        assert(alerts.enqueue(OrisCodeAlert(id: "email-guard-independent", source: "合成邮箱", subject: "邮箱逻辑保留", code: "732915", expires_at: now + 10_000)))
        alerts.dismiss()
        for area in [NSRect(x: 0, y: 40, width: 1440, height: 860), NSRect(x: -1920, y: -200, width: 1920, height: 1040)] {
            let frame = OrisCodeAlertLayout.frame(in: area)
            assert(area.contains(frame) && frame.maxX == area.maxX - 16 && frame.maxY == area.maxY - 16)
        }
        // Exercise both app languages with a fake clipboard and off-screen panels.
        let catalogData = try Data(contentsOf: URL(fileURLWithPath: "src/locales/en.json"))
        let english = try JSONSerialization.jsonObject(with: catalogData) as! [String: String]
        func language(_ value: String) throws {
            let strings = value == "en" ? english : english.mapValues { _ in "" }
            let localized = value == "en" ? strings : Dictionary(uniqueKeysWithValues: english.keys.map { ($0, $0) })
            let data = try JSONSerialization.data(withJSONObject: ["language": value, "strings": localized])
            String(data: data, encoding: .utf8)!.withCString { orisUISetLanguage($0) }
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            alerts.refreshLanguage()
        }
        try language("en")
        let localizedSample = OrisCodeAlert(id: "language-fixture", source: "用户原始来源", subject: "用户原始标题", code: "ABC123", expires_at: now + 60_000)
        clipboard.succeeds = true
        assert(alerts.enqueue(localizedSample))
        assert(alerts.view!.copyButton.title == "Copy")
        assert(alerts.view!.statusLabel.stringValue == "Copied to clipboard")
        assert(alerts.view!.purposeLabel.stringValue == "用户原始标题")
        assert(alerts.view!.sourceLabel.stringValue == "From 用户原始来源 · Verification code")
        try capture("native-code-alert-en.png")
        let copiedBeforeLanguageChange = clipboard.writes.count
        try language("zh")
        assert(alerts.view!.copyButton.title == "复制")
        assert(alerts.view!.statusLabel.stringValue == "已复制到剪贴板")
        assert(alerts.view!.codeLabel.stringValue == "ABC123")
        assert(clipboard.writes.count == copiedBeforeLanguageChange)
        try capture("native-code-alert-zh.png")
        try language("en")
        clipboard.succeeds = false
        assert(!alerts.view!.copyCode(automatic: false))
        assert(alerts.view!.copyButton.title == "Retry copy")
        assert(alerts.view!.statusLabel.stringValue == "Copy failed. Try again")
        try capture("native-code-alert-en-retry.png")
        assert(orisUI("还有 {0} 条新提醒", ["2"]) == "More notifications: 2")
        alerts.dismiss()
        try language("zh")
        print("PASS: native panel rendering, truthful clipboard states, manual retry, FIFO, dedupe, close, expiry, lock guard and multi-display point geometry; real clipboard untouched")
    }
}
