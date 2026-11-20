// AX part of tests/e2e-webkit.sh: the real Tauri WebKit app on the fixture cache.
// No global input, no focus (test seam); AX only inside the test app's window.
// Diagnostics print fixture strings and aggregates only.
// Usage: e2e-webkit <app-binary>
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String, _ code: Int32 = 1) -> Never { FileHandle.standardError.write(Data("E2E FAIL: \(m)\n".utf8)); exit(code) }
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
// WebKit can expose the same name as the title AND the description; take the first one.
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
    if chunk.isEmpty { fail("the app did not report test mode ready") }
    text += String(decoding: chunk, as: UTF8.self)
}
let ax = AXUIElementCreateApplication(app.processIdentifier)
kill(app.processIdentifier, SIGUSR1)

func window() -> AXUIElement? {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    return windows.first { (attr($0, kAXRoleAttribute) as String?) == kAXWindowRole as String && (attr($0, kAXTitleAttribute) as String?) == "up-me-amp" }
}
func all() -> [AXUIElement] { window().map { descendants($0, 16) } ?? [] }
func role(_ e: AXUIElement) -> String { attr(e, kAXRoleAttribute) ?? "" }
let ui: Set<String> = ["Threads", "Graph", "Archive", "Mine", "All", "Sync", "Open in Amp", "Open terminal", "Fork", "Spawn", "Unarchive"]
func dump() {
    var roles: [String: Int] = [:]
    let els = all()
    for e in els { roles[role(e), default: 0] += 1 }
    FileHandle.standardError.write(Data("  window: \(window() != nil); elements: \(els.count); roles: \(roles.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))\n".utf8))
    for e in els {
        let l = label(e)
        if l.hasPrefix("Title ") || ui.contains(l) || l.hasPrefix("Graph: ") || l.hasPrefix("• Title ") {
            FileHandle.standardError.write(Data("  \(role(e)) \"\(l.prefix(60))\"\n".utf8))
        }
    }
}
// Thread rows are table rows (role="row"); the Mine/All buttons are toggle buttons.
let toggleRole = kAXCheckBoxRole as String
func rows() -> [String] { all().filter { role($0) == kAXRowRole as String }.map(label).filter { $0.hasPrefix("Title ") }.sorted() }
func summary() -> String? { all().map(label).first { $0.hasPrefix("Graph: ") } }
func links() -> [String] {
    all().filter { role($0) == kAXStaticTextRole as String }.map(label).filter { $0.contains("→") }
        .map { $0.hasPrefix("• ") ? String($0.dropFirst(2)) : $0 }.sorted()
}
func press(_ r: String, _ name: String, _ match: @escaping (String) -> Bool) {
    let find = { all().first { role($0) == r && match(label($0)) } }
    guard until(10, { find() != nil }), let e = find() else { dump(); fail("no \(r): \(name)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
func expect(_ what: String, _ seconds: Double = 15, _ c: @escaping () -> Bool) {
    guard until(seconds, c) else { dump(); fail(what) }
}

// The stored Mine/All preference is shared with the installed app: set All explicitly.
press(toggleRole, "All") { $0 == "All" }
// Tree (All): A, B, C. Archive: Z.
expect("tree (All) = A, B, C; got \(rows())") { rows() == ["Title A", "Title B", "Title C"] }
print("App tree (All): Title A, Title B, Title C")
press(kAXRadioButtonRole as String, "Archive tab") { $0 == "Archive" }
expect("archive = Z; got \(rows())") { rows() == ["Title Z"] }
print("App archive: Title Z")

// Graph: both link kinds from the CLI-written cache.
press(kAXRadioButtonRole as String, "Graph tab") { $0 == "Graph" }
expect("graph (All): \(summary() ?? "none")") { summary()?.contains("Graph: 3 threads, 2 links") == true }
expect("graph links: \(links())") { links() == ["Title A → Title B (Amp parent)", "Title A → Title C (local link)"] }
print("App graph (All): 3 threads, 2 links (Amp parent A→B, local link A→C)")

// Ownership: Mine = threads created by the current user (u-me): A, C.
press(toggleRole, "Mine") { $0 == "Mine" }
expect("graph (Mine): \(summary() ?? "none")") { summary()?.contains("Graph: 2 threads, 1 links") == true }
press(kAXRadioButtonRole as String, "Threads tab") { $0 == "Threads" }
expect("tree (Mine) = A, C; got \(rows())") { rows() == ["Title A", "Title C"] }
print("App Mine: tree Title A, Title C; graph 2 threads, 1 link")
press(toggleRole, "All") { $0 == "All" }
expect("tree (All) again; got \(rows())") { rows().count == 3 }

// UI action: archive C -> fake amp -> the app's sync -> C moves to the archive.
press(kAXButtonRole as String, "Archive Title C") { $0 == "Archive Title C" }
expect("C left the tree; got \(rows())", 20) { rows() == ["Title A", "Title B"] }
press(kAXRadioButtonRole as String, "Archive tab") { $0 == "Archive" }
expect("archive = C, Z; got \(rows())") { rows() == ["Title C", "Title Z"] }
print("App action Archive: C moved to the archive")
app.terminate()
