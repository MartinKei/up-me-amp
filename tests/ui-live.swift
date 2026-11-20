// Live UI follow-up check, driven by tests/ui-live.sh. Targeted AX only: no global
// input, and the app runs in the no-focus test seam. Fake data only.
// Usage: ui-live <app-binary> <scratch-dir>
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String) -> Never { FileHandle.standardError.write(Data("\(m)\n".utf8)); exit(1) }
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
    [kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute]
        .compactMap { attr(e, $0) as String? }
        .joined(separator: " ")
}

let scratch = CommandLine.arguments[2]
guard AXIsProcessTrusted() else { fail("Grant Accessibility access to the test terminal.") }
// Precondition: an unlocked session. With a locked screen, the app's AX tree has no window
// content (observed: the "window" is the application element, no AXWebArea), so every
// check would fail for a reason outside the app. Skip instead of a misleading failure.
if (CGSessionCopyCurrentDictionary() as? [String: Any])?["CGSSessionScreenIsLocked"] as? Bool == true {
    print("skipped: the macOS session is locked; WebKit exposes no window content to AX")
    exit(77)
}
let app = Process()
app.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
app.arguments = ["--background"]
var env = ProcessInfo.processInfo.environment
env["UMA_SHELL_NO_ACTIVATE"] = "1"
app.environment = env
let errPipe = Pipe()
app.standardError = errPipe
try app.run()
atexit { if app.isRunning { app.terminate() } }
var text = ""
while !text.contains("up-me-amp: test mode ready") {
    let chunk = errPipe.fileHandleForReading.availableData
    if chunk.isEmpty { fail("The app did not report test mode ready") }
    text += String(decoding: chunk, as: UTF8.self)
}
let pid = app.processIdentifier
let ax = AXUIElementCreateApplication(pid)
kill(pid, SIGUSR1)

// Enumerate only the test app's window: never the menu bar (its menus can list private
// recent files), and never another app.
func appWindow() -> AXUIElement? {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    return windows.first {
        (attr($0, kAXRoleAttribute) as String?) == kAXWindowRole as String
            && (attr($0, kAXTitleAttribute) as String?) == "up-me-amp"
    }
}
func all() -> [AXUIElement] { appWindow().map { descendants($0, 16) } ?? [] }
func role(_ e: AXUIElement) -> String { attr(e, kAXRoleAttribute) ?? "" }
/// Diagnostics with fixture or aggregate data only: role counts and labels from an
/// allowlist (fixture titles, the app's own UI strings, the graph summary, fake sync text).
let uiStrings: Set<String> = ["up-me-amp", "Threads", "Graph", "Archive", "Mine", "All", "Sync", "Open in Amp", "Fork", "Spawn", "Unarchive"]
func safe(_ l: String) -> Bool {
    l.hasPrefix("Title ") || uiStrings.contains(l) || l.hasPrefix("Graph: ") || l.hasPrefix("synced ") || l.hasPrefix("No thread data") || l.hasPrefix("Row: Title ")
}
func dump() {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    let elements = all()
    var roles: [String: Int] = [:]
    for e in elements { roles[role(e), default: 0] += 1 }
    FileHandle.standardError.write(Data("  app windows: \(windows.count); test window found: \(appWindow() != nil); elements: \(elements.count)\n".utf8))
    FileHandle.standardError.write(Data("  roles: \(roles.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))\n".utf8))
    if let w = appWindow() {
        let kids: [AXUIElement] = attr(w, kAXChildrenAttribute) ?? []
        FileHandle.standardError.write(Data("  window: role=\(role(w)) direct children: \(kids.map(role).joined(separator: ","))\n".utf8))
    }
    let info = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
    let mine = info.filter { ($0[kCGWindowOwnerPID as String] as? Int32) == pid && ($0[kCGWindowLayer as String] as? Int) == 0 }
    let onscreen = mine.filter { ($0[kCGWindowIsOnscreen as String] as? Bool) == true }.count
    let session = CGSessionCopyCurrentDictionary() as? [String: Any] ?? [:]
    FileHandle.standardError.write(Data("  WindowServer: \(mine.count) layer-0 windows of the app, \(onscreen) on screen; session locked: \(session["CGSSessionScreenIsLocked"] as? Bool ?? false), on console: \(session[kCGSessionOnConsoleKey as String] as? Bool ?? false)\n".utf8))
    for e in elements {
        let l = label(e).trimmingCharacters(in: .whitespaces)
        if safe(l) { FileHandle.standardError.write(Data("  \(role(e)) \"\(l.prefix(60))\"\n".utf8)) }
    }
}
func find(_ r: String, _ match: (String) -> Bool) -> AXUIElement? {
    all().first { role($0) == r && match(label($0).trimmingCharacters(in: .whitespaces)) }
}
func press(_ r: String, _ name: String, _ match: @escaping (String) -> Bool) {
    guard until(10, { find(r, match) != nil }), let e = find(r, match) else { dump(); fail("No \(r): \(name)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
let rowRole = kAXCheckBoxRole as String  // thread rows and owner buttons are toggle buttons
func rows() -> [String] {
    all().filter { role($0) == rowRole }.map { label($0).trimmingCharacters(in: .whitespaces) }
        .filter { $0.hasPrefix("Title ") }.map { String($0.prefix(7)) }
}
func texts() -> [String] {
    all().filter { role($0) == kAXStaticTextRole as String }
        .map { label($0).trimmingCharacters(in: .whitespaces) }
        .map { $0.hasPrefix("• ") ? String($0.dropFirst(2)) : $0 }
}
func graphOrder() -> [String] {
    // Ordered list items: WebKit prefixes "1. ", "2. ", …
    texts().compactMap { t in t.range(of: "Row: ").map { String(t[$0.upperBound...]) } }
}
func summary() -> String? { all().map(label).first { $0.contains("Graph: ") } }
func indicator() -> Bool { all().contains { label($0).contains("Syncing") } }

// 1. Tree with All (default): 6 active threads.
guard until(15, { rows().count == 6 }) else { dump(); fail("All: expected 6 rows, got \(rows())") }
print("All: tree shows 6 active threads")

// 2. Sync indicator: only during a sync.
guard !indicator() else { fail("The sync indicator shows without a sync") }
FileManager.default.createFile(atPath: "\(scratch)/slow", contents: Data())
press(kAXButtonRole as String, "Sync") { $0 == "Sync" }
let shown = until(3, indicator)
let shownAt = now()
try? FileManager.default.removeItem(atPath: "\(scratch)/slow")
guard shown else { dump(); fail("The sync indicator did not show during the sync") }
guard until(15, { !indicator() }) else { fail("The sync indicator stayed after the sync") }
print(String(format: "Sync indicator: shown during the sync, hidden %.0f ms later", now() - shownAt))

// 3. Graph with All: row order newest first, ties by ID; both link kinds.
press(kAXRadioButtonRole as String, "Graph tab") { $0 == "Graph" }
guard until(15, { summary()?.contains("Graph: 6 threads, 5 links") == true }) else { dump(); fail("All graph: \(summary() ?? "none")") }
let expectedAll = ["Title A", "Title B", "Title C", "Title D", "Title F", "Title L"]
guard until(5, { graphOrder() == expectedAll }) else { dump(); fail("All graph order: \(graphOrder())") }
print("Graph (All): 6 threads, 5 links; rows top to bottom: \(graphOrder().joined(separator: ", "))")

// 4. Screenshot of the test window (fake data), when the system allows it.
let windows = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
if let wid = windows.first(where: {
    ($0[kCGWindowOwnerPID as String] as? Int32) == pid && ($0[kCGWindowLayer as String] as? Int) == 0
        && (($0[kCGWindowBounds as String] as? NSDictionary).flatMap { CGRect(dictionaryRepresentation: $0 as CFDictionary) }?.width ?? 0) == 720
})?[kCGWindowNumber as String] as? CGWindowID {
    usleep(500_000)
    let p = Process()
    p.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
    p.arguments = ["-x", "-o", "-l\(wid)", "\(scratch)/window.png"]
    try p.run()
    p.waitUntilExit()
    print("Screenshot: \(p.terminationStatus == 0 ? "taken" : "not taken (status \(p.terminationStatus))")")
    // Pixel check of the graph area (fake data): mostly the charcoal --bg, plus pixels in
    // the idle-node color (--state-idle) and the label color (--text). A full gray or
    // empty surface fails. AX alone cannot see the WebGL drawing.
    if let image = NSImage(contentsOfFile: "\(scratch)/window.png"),
       let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil),
       let data = cg.dataProvider?.data, let bytes = CFDataGetBytePtr(data) {
        let (w, h, bpr) = (cg.width, cg.height, cg.bytesPerRow)
        func near(_ x: Int, _ y: Int, _ r: Int, _ g: Int, _ b: Int, _ tol: Int) -> Bool {
            let o = y * bpr + x * 4
            return abs(Int(bytes[o]) - r) <= tol && abs(Int(bytes[o + 1]) - g) <= tol && abs(Int(bytes[o + 2]) - b) <= tol
        }
        var total = 0, bg = 0, idle = 0, label = 0
        // The graph area: below the header (~22%) and above the legend and footer (~12%).
        for y in stride(from: h * 22 / 100, to: h * 85 / 100, by: 2) {
            for x in stride(from: 0, to: w, by: 2) {
                total += 1
                if near(x, y, 0x1f, 0x22, 0x27, 6) { bg += 1 }
                if near(x, y, 0x8f, 0xb4, 0x7a, 24) { idle += 1 }
                if near(x, y, 0xe4, 0xe6, 0xea, 24) { label += 1 }
            }
        }
        let bgShare = Double(bg) / Double(max(total, 1))
        print(String(format: "Pixels: background %.0f%%, idle-node pixels %d, label pixels %d", bgShare * 100, idle, label))
        guard bgShare > 0.6, idle > 20, label > 50 else { fail("The graph did not draw nodes and labels on the charcoal canvas") }
    } else {
        fail("Cannot read the screenshot")
    }
}

// 5. Mine: only the current user's threads, in the graph and in the tree.
press(rowRole, "Mine") { $0 == "Mine" }
guard until(10, { summary()?.contains("Graph: 4 threads, 2 links") == true }) else { dump(); fail("Mine graph: \(summary() ?? "none")") }
guard until(5, { graphOrder() == ["Title A", "Title C", "Title D", "Title L"] }) else { fail("Mine graph order: \(graphOrder())") }
print("Graph (Mine): 4 threads, 2 links; rows: \(graphOrder().joined(separator: ", "))")
press(kAXRadioButtonRole as String, "Threads tab") { $0 == "Threads" }
guard until(10, { rows().sorted() == ["Title A", "Title C", "Title D", "Title L"] }) else { dump(); fail("Mine tree: \(rows())") }
print("Tree (Mine): \(rows().sorted().joined(separator: ", "))")
press(rowRole, "All") { $0 == "All" }
guard until(10, { rows().count == 6 }) else { fail("All again: \(rows())") }
print("All again: 6 rows")
app.terminate()
