// AX part of tests/settings-live.sh. Targeted AX only inside the test app's window; no global
// input, no focus. The test bundle has its own WebKit storage (own bundle identifier).
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String) -> Never { FileHandle.standardError.write(Data("SETTINGS FAIL: \(m)\n".utf8)); exit(1) }
func until(_ s: Double, _ c: () -> Bool) -> Bool {
    let d = now() + s * 1000
    repeat { if c() { return true }; usleep(50_000) } while now() < d
    return false
}
func attr<T>(_ e: AXUIElement, _ n: String) -> T? {
    var v: CFTypeRef?
    guard AXUIElementCopyAttributeValue(e, n as CFString, &v) == .success else { return nil }
    return v as? T
}
func descendants(_ root: AXUIElement, _ depth: Int) -> [AXUIElement] {
    guard depth > 0 else { return [root] }
    let children: [AXUIElement] = attr(root, kAXChildrenAttribute) ?? []
    return [root] + children.flatMap { descendants($0, depth - 1) }
}
func label(_ e: AXUIElement) -> String {
    [kAXDescriptionAttribute, kAXTitleAttribute, kAXValueAttribute]
        .compactMap { attr(e, $0) as String? }
        .map { $0.trimmingCharacters(in: .whitespaces) }
        .first { !$0.isEmpty } ?? ""
}

guard AXIsProcessTrusted() else { fail("Grant Accessibility access to the test terminal.") }
if (CGSessionCopyCurrentDictionary() as? [String: Any])?["CGSSessionScreenIsLocked"] as? Bool == true {
    print("skipped: the macOS session is locked; WebKit exposes no window content to AX")
    exit(77)
}
let binary = CommandLine.arguments[1]
let shotPath = CommandLine.arguments[2]

var app = Process()
var ax = AXUIElementCreateApplication(0)
func launch() {
    app = Process()
    app.executableURL = URL(fileURLWithPath: binary)
    app.arguments = ["--background"]
    var env = ProcessInfo.processInfo.environment
    env["UMA_SHELL_NO_ACTIVATE"] = "1"
    app.environment = env
    let errPipe = Pipe()
    app.standardError = errPipe
    try! app.run()
    var text = ""
    while !text.contains("up-me-amp: test mode ready") {
        let chunk = errPipe.fileHandleForReading.availableData
        if chunk.isEmpty { fail("the app did not report test mode ready") }
        text += String(decoding: chunk, as: UTF8.self)
    }
    ax = AXUIElementCreateApplication(app.processIdentifier)
    kill(app.processIdentifier, SIGUSR1)
}
func stop() {
    if app.isRunning { app.terminate(); app.waitUntilExit() }
}
atexit { if app.isRunning { app.terminate() } }

func window() -> AXUIElement? {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    return windows.first { (attr($0, kAXRoleAttribute) as String?) == kAXWindowRole as String && (attr($0, kAXTitleAttribute) as String?) == "up-me-amp" }
}
func all() -> [AXUIElement] { window().map { descendants($0, 18) } ?? [] }
func role(_ e: AXUIElement) -> String { attr(e, kAXRoleAttribute) ?? "" }
func find(_ r: String, _ match: (String) -> Bool) -> AXUIElement? { all().first { role($0) == r && match(label($0)) } }
func press(_ r: String, _ name: String, _ match: @escaping (String) -> Bool) {
    guard until(10, { find(r, match) != nil }), let e = find(r, match) else { fail("no \(r): \(name)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
func expect(_ what: String, _ c: @escaping () -> Bool) { guard until(15, c) else { fail(what) } }
func radio(_ name: String) -> AXUIElement? { find(kAXRadioButtonRole as String, { $0 == name }) }
func selected(_ name: String) -> Bool { radio(name).flatMap { attr($0, kAXValueAttribute) as NSNumber? }?.intValue == 1 }

/// Share of pixels in the content area (below the header) close to the given color.
func share(_ r: Int, _ g: Int, _ b: Int, _ tol: Int = 8) -> Double {
    let windows = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
    guard let wid = windows.first(where: {
        ($0[kCGWindowOwnerPID as String] as? Int32) == app.processIdentifier && ($0[kCGWindowLayer as String] as? Int) == 0
            && (($0[kCGWindowBounds as String] as? NSDictionary).flatMap { CGRect(dictionaryRepresentation: $0 as CFDictionary) }?.width ?? 0) == 720
    })?[kCGWindowNumber as String] as? CGWindowID else { fail("no test window") }
    usleep(500_000)
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-o", "-l\(wid)", shotPath]
    try! p.run()
    p.waitUntilExit()
    guard let image = NSImage(contentsOfFile: shotPath), let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil),
          let data = cg.dataProvider?.data, let bytes = CFDataGetBytePtr(data) else { fail("cannot read the screenshot") }
    let (w, h, bpr) = (cg.width, cg.height, cg.bytesPerRow)
    var total = 0, hit = 0
    for y in stride(from: h * 30 / 100, to: h * 85 / 100, by: 3) {
        for x in stride(from: 0, to: w, by: 3) {
            let o = y * bpr + x * 4
            total += 1
            if abs(Int(bytes[o]) - r) <= tol && abs(Int(bytes[o + 1]) - g) <= tol && abs(Int(bytes[o + 2]) - b) <= tol { hit += 1 }
        }
    }
    return Double(hit) / Double(max(total, 1))
}

/// The view tabs: visible label, tooltip (AXHelp), and aria-keyshortcuts.
func tabs() -> [String] {
    ["Threads", "Graph", "Archive"].map { name in
        guard let t = radio(name) else { return "\(name): missing" }
        let help: String = attr(t, kAXHelpAttribute) ?? "-"
        let keys: String = attr(t, "AXKeyShortcutsValue") ?? "-"
        return "\(label(t))|\(help)|\(keys)"
    }
}
let defaultTabs = ["Threads|Threads (F1)|F1", "Graph|Graph (F2)|F2", "Archive|Archive (F3)|F3"]

launch()
expect("tab tooltips and keys at load: \(tabs())") { tabs() == defaultTabs }
print("Tabs at load: \(tabs().joined(separator: ", "))")
// 1. Settings page: defaults.
press(kAXButtonRole as String, "Settings") { $0 == "Settings" }
expect("theme radios") { radio("System") != nil && radio("Dark") != nil && radio("Light") != nil }
expect("System selected by default") { selected("System") }
expect("Amp orb selected by default") { selected("Amp orb") }
// aria-pressed: WebKit exposes the recorders as toggle buttons, so match by label only.
let shortcuts = all().map(label).filter { $0.hasPrefix("Shortcut for ") }
let expected = ["Shortcut for Open in Amp: ⌘⌥O", "Shortcut for Fork: ⌘⌥F", "Shortcut for Spawn: ⌘⌥S",
                "Shortcut for Archive or Unarchive: ⌘⌥A", "Shortcut for Open terminal: ⌘⌥T", "Shortcut for Search: ⌘F",
                "Shortcut for Show Threads: F1", "Shortcut for Show Graph: F2", "Shortcut for Show Archive: F3"]
guard shortcuts == expected else { fail("default shortcuts: \(shortcuts)") }
guard all().contains(where: { label($0).contains("does not start an orb") }) else { fail("executor note") }
print("Settings defaults: System, Amp orb, shortcuts \(shortcuts.map { $0.components(separatedBy: ": ").last! }.joined(separator: " "))")

// 2. Theme by pixels: Light and Dark backgrounds.
press(kAXRadioButtonRole as String, "Light") { $0 == "Light" }
let light = share(0xf6, 0xf7, 0xf9)
press(kAXRadioButtonRole as String, "Dark") { $0 == "Dark" }
let dark = share(0x1f, 0x22, 0x27)
print(String(format: "Theme pixels: Light background %.0f%%, Dark background %.0f%%", light * 100, dark * 100))
guard light > 0.5, dark > 0.5 else { fail("theme backgrounds") }

// 3. Persistence: Light survives a restart.
press(kAXRadioButtonRole as String, "Light") { $0 == "Light" }
sleep(2) // WebKit writes localStorage to disk asynchronously.
stop()
launch()
expect("tab tooltips and keys after a restart: \(tabs())") { tabs() == defaultTabs }
press(kAXButtonRole as String, "Settings") { $0 == "Settings" }
expect("Light kept after a restart") { selected("Light") }
print("Persistence: Light is still selected after a restart")

// 4. The graph under the light theme: light canvas, dark labels.
press(kAXButtonRole as String, "Done") { $0 == "Done" }
press(kAXRadioButtonRole as String, "Graph tab") { $0 == "Graph" }
expect("graph rendered") { all().contains { label($0).hasPrefix("Graph: ") } }
let graphBg = share(0xf6, 0xf7, 0xf9)
let graphText = share(0x1f, 0x23, 0x28, 30)
print(String(format: "Graph under Light: background %.0f%%, label pixels %.2f%%", graphBg * 100, graphText * 100))
guard graphBg > 0.5, graphText > 0.0002 else { fail("the graph does not follow the light theme") }

// 5. Back to the defaults: System, Amp orb, default shortcuts.
press(kAXButtonRole as String, "Settings") { $0 == "Settings" }
press(kAXRadioButtonRole as String, "System") { $0 == "System" }
press(kAXRadioButtonRole as String, "Amp orb") { $0 == "Amp orb" }
press(kAXButtonRole as String, "Reset all shortcuts") { $0 == "Reset all shortcuts" }
expect("defaults restored") { selected("System") && selected("Amp orb") }
expect("tab tooltips and keys after Reset all: \(tabs())") { tabs() == defaultTabs }
print("Restored: System, Amp orb, default shortcuts")
stop()
print("SETTINGS PASS")
