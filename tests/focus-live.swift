// AX part of tests/focus-live.sh. Targeted AX only inside the test app's window: AXPress,
// and AXFocused on the Search field of the test window. No global input, no app activation.
// Usage: focus-live <app-binary> <scratch-dir>
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String) -> Never { FileHandle.standardError.write(Data("FOCUS FAIL: \(m)\n".utf8)); exit(1) }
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
let scratch = CommandLine.arguments[2]
let uma = CommandLine.arguments[3]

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
func stop() { if app.isRunning { app.terminate(); app.waitUntilExit() } }
atexit { if app.isRunning { app.terminate() } }

func window() -> AXUIElement? {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    return windows.first { (attr($0, kAXTitleAttribute) as String?) == "up-me-amp" }
}
func all() -> [AXUIElement] { window().map { descendants($0, 20) } ?? [] }
func role(_ e: AXUIElement) -> String { attr(e, kAXRoleAttribute) ?? "" }
func dump() {
    for e in all() where role(e) != "AXGroup" || !label(e).isEmpty {
        let f = (attr(e, kAXFocusedAttribute) as Bool?) == true ? " [focused]" : ""
        FileHandle.standardError.write(Data("  \(role(e)) \"\(label(e).prefix(70))\"\(f)\n".utf8))
    }
}
func find(_ r: String, _ match: (String) -> Bool) -> AXUIElement? { all().first { role($0) == r && match(label($0)) } }
func press(_ r: String, _ name: String, _ match: @escaping (String) -> Bool) {
    guard until(10, { find(r, match) != nil }), let e = find(r, match) else { dump(); fail("no \(r): \(name)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
func expect(_ what: String, _ c: @escaping () -> Bool) { guard until(15, c) else { dump(); fail(what) } }
func rows() -> [String] { all().filter { role($0) == kAXRowRole as String }.map(label).filter { $0.hasPrefix("Title ") } }
/// The label of the focused element in the test window ("" when none).
func focused() -> String {
    guard let e = all().first(where: { (attr($0, kAXFocusedAttribute) as Bool?) == true }) else { return "" }
    return "\(role(e)):\(label(e))"
}
func tab(_ name: String) { press(kAXRadioButtonRole as String, "\(name) tab") { $0 == name } }
func edit(_ file: String, _ change: (String) -> String) {
    let path = "\(scratch)/\(file)"
    let old = try! String(contentsOfFile: path, encoding: .utf8)
    try! change(old).write(toFile: path, atomically: true, encoding: .utf8)
}
func sync() { press(kAXButtonRole as String, "Sync") { $0 == "Sync" } }
/// A sync by the CLI: the app sees it on its next poll; no press moves the focus.
func cliSync() {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: uma)
    p.arguments = ["sync"]
    p.standardOutput = FileHandle.nullDevice
    try! p.run()
    p.waitUntilExit()
    guard p.terminationStatus == 0 else { fail("uma sync failed") }
    // The page poll is throttled in a background app: the test seam (SIGUSR2) asks the page
    // to refresh from the cache, as after the app's own sync. No press, so no focus change.
    kill(app.processIdentifier, SIGUSR2)
}
let row = kAXRowRole as String

// 1. Cold open without a cache: no rows yet. Someone uses Search while the app waits.
launch()
expect("the window content") { find(kAXTextFieldRole as String, { $0 == "Search threads" }) != nil }
usleep(1_500_000) // the first snapshot: no cache, so no rows
guard rows().isEmpty else { fail("rows before the first sync: \(rows())") }
guard let search = find(kAXTextFieldRole as String, { $0 == "Search threads" }) else { dump(); fail("Search field") }
let set = AXUIElementSetAttributeValue(search, kAXFocusedAttribute as CFString, kCFBooleanTrue)
expect("Search has the focus (\(set.rawValue)); focused: \(focused())") { focused() == "AXTextField:Search threads" }
sync()
expect("rows after the first sync: \(rows())") { rows() == ["Title A", "Title B", "Title C", "Title D"] }
usleep(800_000)
// The AXPress on Sync took the focus from Search (the button is disabled during the sync).
// Either way the user interacted: no row may take the focus when the rows arrive.
guard !focused().hasPrefix("\(row):") else { dump(); fail("the first rows took the focus: \(focused())") }
print("Cold open: no rows at first; after Search and Sync were used, the arriving rows took no focus (focus: \(focused().isEmpty ? "page" : focused()))")

// 2. Activation by the tab (AXPress = its click path): the first row is selected and focused.
tab("Threads")
expect("Threads: first row focused; focused: \(focused())") { focused() == "\(row):Title A" }
print("Threads tab: first row Title A selected and focused")

// 3. Empty view: Archive has no rows; the Archive tab keeps the focus.
tab("Archive")
expect("empty Archive: the tab has the focus; focused: \(focused())") { focused() == "\(kAXRadioButtonRole):Archive" }
print("Empty Archive: the focus stays on the Archive tab")

// 4. A refresh keeps the selection; a gone row falls back to the row at its position.
tab("Threads")
press(row, "row Title B") { $0 == "Title B" }
expect("Title B focused; focused: \(focused())") { focused() == "\(row):Title B" }
edit("all.json") { $0.replacingOccurrences(of: "\"Title D\"", with: "\"Title D renamed\"") }
edit("active.json") { $0.replacingOccurrences(of: "\"Title D\"", with: "\"Title D renamed\"") }
cliSync()
expect("rename visible") { rows().contains("Title D renamed") }
guard focused() == "\(row):Title B" else { dump(); fail("the refresh moved the focus: \(focused())") }
print("Refresh (CLI sync, page refresh; a rename): Title B keeps the selection and the focus")
// Archive B: it leaves the active list.
edit("active.json") { old in
    let items = old.dropFirst().dropLast().components(separatedBy: "},{")
    let kept = items.filter { !$0.contains("\"Title B\"") }
    return "[" + kept.joined(separator: "},{") + "]"
}
cliSync()
expect("Title B gone: \(rows())") { rows() == ["Title A", "Title C", "Title D renamed"] }
expect("fallback to the row at the old position (Title C); focused: \(focused())") { focused() == "\(row):Title C" }
print("Refresh (CLI sync, page refresh; Title B archived): selection and focus moved to Title C, at its old position")

// 5. Archive and the lazy Graph: the first row or card after the activation.
tab("Archive")
expect("Archive: Title B focused; focused: \(focused())") { focused() == "\(row):Title B" }
tab("Graph")
expect("Graph: first card focused after the lazy mount; focused: \(focused())") { focused() == "\(row):Title A" }
print("Archive tab: Title B focused; Graph tab: first card Title A focused after the lazy mount")
stop()

// 6. Cold open with a cache: the first row gets the focus without any interaction.
launch()
expect("cold open: first row focused; focused: \(focused())") { focused() == "\(row):Title A" }
print("Cold open with rows: first row Title A selected and focused")
stop()
print("FOCUS PASS")
