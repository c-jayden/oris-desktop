// Read-only discovery checks. Fixture app bundles are never launched.
import AppKit

@main
struct ApplicationChecks {
    static func main() throws {
        let fm = FileManager.default
        let root = fm.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? fm.removeItem(at: root) }
        func fixture(_ path: String, _ id: String, _ extra: [String: Any] = [:]) throws {
            let contents = root.appendingPathComponent(path).appendingPathComponent("Contents")
            try fm.createDirectory(at: contents, withIntermediateDirectories: true)
            var info: [String: Any] = ["CFBundleIdentifier": id, "CFBundlePackageType": "APPL", "CFBundleName": id]
            info.merge(extra) { _, new in new }
            let data = try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
            try data.write(to: contents.appendingPathComponent("Info.plist"))
        }
        try fixture("Main.app", "test.main", ["CFBundleDisplayName": "Main App"])
        let localized = root.appendingPathComponent("Main.app/Contents/Resources/zh_CN.lproj")
        try fm.createDirectory(at: localized, withIntermediateDirectories: true)
        try PropertyListSerialization.data(fromPropertyList: ["CFBundleDisplayName": "微信", "CFBundleName": "微信"], format: .xml, options: 0).write(to: localized.appendingPathComponent("InfoPlist.strings"))
        try fixture("Main.app/Contents/Helpers/Helper.app", "test.helper")
        try fixture("Background.app", "test.background", ["LSBackgroundOnly": true])
        try fixture("Menu.app", "test.menu", ["LSUIElement": true])
        try fixture("Utilities/Tool.app", "test.utility")
        try fixture(".Hidden.app", "test.hidden")
        try fixture("NotAnApp.app", "test.bundle", ["CFBundlePackageType": "BNDL"])
        let apps = orisApplicationList(roots: [root, root], includeIcons: false)
        precondition(Set(apps.map(\.bundle_id)) == Set(["test.main", "test.menu", "test.utility"]))
        precondition(apps.first { $0.bundle_id == "test.main" }?.name == "微信")
        let named = apps.first { $0.bundle_id == "test.main" }!
        precondition(named.aliases.contains("Main App"))
        // Confirm actual WeChat localization when it is installed, without launching it.
        for (path, expected) in [("/Applications/WeChat.app", "微信"), ("/Applications/wechatwebdevtools.app", "微信开发者工具")] {
            let url = URL(fileURLWithPath: path)
            if let bundle = Bundle(url: url) { precondition(orisAppNames(bundle, url: url).name == expected) }
        }
        // Confirm Finder icons can be converted without opening any application.
        let system = orisApplicationList(roots: [URL(fileURLWithPath: "/System/Applications")])
        precondition(!system.isEmpty)
        for app in system {
            guard let encoded = app.icon?.split(separator: ",", maxSplits: 1).last,
                let data = Data(base64Encoded: String(encoded)),
                let image = NSBitmapImageRep(data: data) else { preconditionFailure("Missing app icon") }
            precondition(image.pixelsWide == 64 && image.pixelsHigh == 64)
        }
        print("Application filtering passed; \(system.count) local system icons decoded at 64 x 64.")
    }
}
