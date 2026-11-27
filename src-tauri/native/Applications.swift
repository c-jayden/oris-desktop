// Discover user-facing application bundles without mixing in running helpers.
import AppKit

struct OrisApplication: Encodable {
  let bundle_id: String
  let name: String
  let icon: String?
  let aliases: [String]
}

private func appIcon(_ url: URL) -> String? {
  let renderBitmap = { () -> NSBitmapImageRep? in
    let icon = NSWorkspace.shared.icon(forFile: url.path)
    guard
      let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 64, pixelsHigh: 64,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0),
      let context = NSGraphicsContext(bitmapImageRep: bitmap)
    else { return nil }
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = context
    icon.draw(
      in: NSRect(x: 0, y: 0, width: 64, height: 64), from: .zero,
      operation: .copy, fraction: 1)
    return bitmap
  }
  // AppKit drawing stays on the main thread; PNG encoding and base64 run off it.
  let bitmap = Thread.isMainThread ? renderBitmap() : DispatchQueue.main.sync(execute: renderBitmap)
  guard let png = bitmap?.representation(using: .png, properties: [:]) else { return nil }
  return "data:image/png;base64," + png.base64EncodedString()
}

// ORIS currently has a Chinese UI. Read that localization explicitly rather than
// inheriting the development executable's English bundle language.
func orisAppNames(_ bundle: Bundle, url: URL) -> (name: String, aliases: [String]) {
  func localizedNames(_ preferences: [String]) -> [String] {
    let languages = Bundle.preferredLocalizations(
      from: bundle.localizations, forPreferences: preferences)
    for language in languages {
      guard
        let resource = bundle.resourceURL?.appendingPathComponent(
          "\(language).lproj/InfoPlist.strings"),
        let data = try? Data(contentsOf: resource),
        let dictionary = try? PropertyListSerialization.propertyList(from: data, format: nil)
          as? [String: Any]
      else { continue }
      let names = ["CFBundleDisplayName", "CFBundleName"].compactMap { dictionary[$0] as? String }
        .filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
      if !names.isEmpty { return names }
    }
    return []
  }
  let display = FileManager.default.displayName(atPath: url.path)
  let finderName = display.hasSuffix(".app") ? String(display.dropLast(4)) : display
  let chinese = localizedNames(["zh-Hans", "zh-CN", "zh"])
  let english = localizedNames(["en", "en-GB"])
  let original = ["CFBundleDisplayName", "CFBundleName"].compactMap {
    bundle.infoDictionary?[$0] as? String
  }.filter { !$0.isEmpty }
  let name = chinese.first ?? original.first ?? finderName
  var seen = Set<String>()
  let aliases =
    ([name, finderName, url.deletingPathExtension().lastPathComponent] + chinese + english
    + original)
    .filter { !$0.isEmpty && seen.insert($0).inserted }
  return (name, aliases)
}

func orisApplicationList(roots: [URL], includeIcons: Bool = true) -> [OrisApplication] {
  let fm = FileManager.default
  var apps: [String: OrisApplication] = [:]
  for root in roots {
    guard
      let entries = fm.enumerator(
        at: root,
        includingPropertiesForKeys: [.isDirectoryKey],
        options: [.skipsHiddenFiles, .skipsPackageDescendants])
    else { continue }
    for case let url as URL in entries where url.pathExtension.lowercased() == "app" {
      // Never descend into Contents/Frameworks, PlugIns, or embedded helper apps.
      entries.skipDescendants()
      guard let bundle = Bundle(url: url), let id = bundle.bundleIdentifier,
        bundle.object(forInfoDictionaryKey: "CFBundlePackageType") as? String == "APPL",
        bundle.object(forInfoDictionaryKey: "LSBackgroundOnly") as? Bool != true,
        apps[id] == nil
      else { continue }
      let names = orisAppNames(bundle, url: url)
      // Menu-bar apps may use LSUIElement and are still real selectable apps.
      apps[id] = OrisApplication(
        bundle_id: id, name: names.name,
        icon: includeIcons ? appIcon(url) : nil, aliases: names.aliases)
    }
  }
  return apps.values.sorted { $0.name.localizedStandardCompare($1.name) == .orderedAscending }
}

private let appListCacheLock = NSLock()
private var appListCacheJSON: String?
private var appListCacheAt: TimeInterval = 0

@_cdecl("oris_installed_applications")
public func orisInstalledApplications() -> UnsafeMutablePointer<CChar>? {
  let now = ProcessInfo.processInfo.systemUptime
  appListCacheLock.lock()
  if let cached = appListCacheJSON, now - appListCacheAt < 30 {
    appListCacheLock.unlock()
    return strdup(cached)
  }
  appListCacheLock.unlock()
  let roots = [
    URL(fileURLWithPath: "/Applications"), URL(fileURLWithPath: "/System/Applications"),
    FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications"),
  ]
  let apps = orisApplicationList(roots: roots)
  guard let data = try? JSONEncoder().encode(apps), let json = String(data: data, encoding: .utf8)
  else { return nil }
  appListCacheLock.lock()
  appListCacheJSON = json
  appListCacheAt = ProcessInfo.processInfo.systemUptime
  appListCacheLock.unlock()
  return strdup(json)
}
