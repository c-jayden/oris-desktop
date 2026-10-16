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
        let clipboard = FakeClipboard()
        let alerts = OrisCodeAlerts(clipboard: clipboard, blocked: { locked }, now: { now }, showWindows: false, automaticallyTick: false)
        func capture(_ name: String) throws {
            guard let directory = ProcessInfo.processInfo.environment["ORIS_FIXTURE_OUTPUT"], let view = alerts.view else { return }
            view.layoutSubtreeIfNeeded()
            func descendants(_ parent: NSView) -> [NSView] { parent.subviews.flatMap { [$0] + descendants($0) } }
            let close = descendants(view).compactMap { $0 as? NSButton }.first { $0.toolTip == "关闭" }!
            let closeRect = view.convert(close.bounds, from: close)
            assert(closeRect.maxX >= view.bounds.maxX - 20 && closeRect.maxX <= view.bounds.maxX - 12)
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
        assert(alerts.view?.statusLabel.stringValue == "未能写入剪贴板，请点击重试复制")
        try capture("native-code-alert-copy-failure.png")
        assert(alerts.panel?.canBecomeKey == false && alerts.panel?.canBecomeMain == false)
        assert(alerts.panel?.sharingType == NSWindow.SharingType.none)
        clipboard.succeeds = true
        assert(alerts.view?.copyCode(automatic: false) == true)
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
        alerts.dismiss()
        assert(alerts.currentID == "synthetic-two")
        assert(alerts.view?.statusLabel.stringValue == "已自动复制到剪贴板")
        assert(clipboard.writes.last == "739104")
        try capture("native-code-alert.png")
        alerts.dismiss()
        assert(alerts.currentID == nil && !alerts.enqueue(second))
        let long = OrisCodeAlert(id: "long-source", source: "很长的账户服务来源名称与安全验证中心 <security@long-domain.example.test>", subject: "登录验证与业务操作确认的较长邮件标题 · 合成样本", code: "548291", expires_at: now + 60_000)
        assert(alerts.enqueue(long))
        try capture("native-code-alert-long-source.png")
        alerts.dismiss()
        let third = OrisCodeAlert(id: "synthetic-three", source: "示例", subject: "过期测试", code: "231485", expires_at: now + 1000)
        assert(alerts.enqueue(third)); now += 1001; alerts.pulse()
        assert(alerts.currentID == nil)
        let prior = clipboard.writes.count
        locked = true
        assert(!alerts.enqueue(OrisCodeAlert(id: "locked", source: "示例", subject: "锁屏测试", code: "548219", expires_at: now + 1000)))
        assert(clipboard.writes.count == prior)
        for area in [NSRect(x: 0, y: 40, width: 1440, height: 860), NSRect(x: -1920, y: -200, width: 1920, height: 1040)] {
            let frame = OrisCodeAlertLayout.frame(in: area)
            assert(area.contains(frame) && frame.maxX == area.maxX - 16 && frame.maxY == area.maxY - 16)
        }
        print("PASS: native panel rendering, truthful clipboard states, manual retry, FIFO, dedupe, close, expiry, lock guard and multi-display point geometry; real clipboard untouched")
    }
}
