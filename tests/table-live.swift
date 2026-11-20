// AX part of tests/table-live.sh. Targeted AX only inside the test app's window; no global
// input, no focus. Diagnostics print fixture strings and aggregates only.
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String) -> Never { FileHandle.standardError.write(Data("TABLE FAIL: \(m)\n".utf8)); exit(1) }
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
func all() -> [AXUIElement] { window().map { descendants($0, 18) } ?? [] }
func role(_ e: AXUIElement) -> String { attr(e, kAXRoleAttribute) ?? "" }
func dump() {
    var roles: [String: Int] = [:]
    let els = all()
    for e in els { roles[role(e), default: 0] += 1 }
    FileHandle.standardError.write(Data("  elements: \(els.count); roles: \(roles.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " "))\n".utf8))
    for e in els where label(e).contains("Title ") || ["Fork…", "Spawn…", "Archive", "Unarchive", "Open in Amp", "Open terminal"].contains(label(e)) {
        FileHandle.standardError.write(Data("  \(role(e)) \"\(label(e).prefix(70))\"\n".utf8))
    }
}
func find(_ r: String, _ match: (String) -> Bool) -> AXUIElement? { all().first { role($0) == r && match(label($0)) } }
func press(_ r: String, _ name: String, _ match: @escaping (String) -> Bool) {
    guard until(10, { find(r, match) != nil }), let e = find(r, match) else { dump(); fail("no \(r): \(name)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
func expect(_ what: String, _ c: @escaping () -> Bool) { guard until(15, c) else { dump(); fail(what) } }
func rowInfo() -> [String] {
    all().filter { role($0) == kAXRowRole as String }.compactMap { r -> String? in
        let l = label(r)
        guard l.hasPrefix("Title ") else { return nil }
        let level: NSNumber? = attr(r, "AXDisclosureLevel")
        return "\(l)@\(level?.intValue ?? -1)"
    }
}

// 1. The table: rows with hierarchy, columns, icon buttons; no bottom action bar.
expect("rows A > B > C; got \(rowInfo())") { rowInfo() == ["Title A@0", "Title B@1", "Title C@2"] }
let headers = all().filter { role($0) == "AXCell" || role($0) == "AXColumnHeader" || role($0) == "AXGroup" }.map(label)
for h in ["Title", "Status", "Folder", "Updated", "Actions"] where !headers.contains(h) && find(kAXStaticTextRole as String, { $0 == h }) == nil {
    dump(); fail("column header \(h) missing")
}
guard find("AXGroup", { $0.contains("Selected thread") }) == nil else { fail("the bottom action bar is still there") }
for name in ["Open Title A in Amp", "Archive Title A", "More actions for Title A"] {
    expect("icon button \(name)") { find(kAXButtonRole as String, { $0 == name }) != nil }
}
print("Table: rows Title A, Title B, Title C at levels 0, 1, 2; columns Title/Status/Folder/Updated/Actions; icon buttons; no bottom bar")

// 2. More menu on a busy thread: Spawn disabled with its reason.
press(kAXButtonRole as String, "More actions for Title B") { $0 == "More actions for Title B" }
expect("menu for Title B") { find(kAXMenuRole as String, { $0.contains("Actions for Title B") }) != nil }
let items = all().filter { role($0) == kAXMenuItemRole as String }
let spawn = items.first { label($0).hasPrefix("Spawn") }
guard let spawn else { dump(); fail("no Spawn item") }
let enabled: Bool? = attr(spawn, kAXEnabledAttribute)
guard enabled == false || label(spawn).contains("needs an idle thread") else { dump(); fail("Spawn on a busy thread is not disabled") }
guard all().contains(where: { label($0).contains("Spawn needs an idle thread (now: running_tools)") }) else { dump(); fail("no reason for the disabled Spawn") }
print("More menu (Title B, running_tools): \(items.count) items; Spawn disabled, reason shown")
// Close it with a targeted AX press outside? Use the Cancel path: press an enabled item later.

// 3. Context menu through AXShowMenu on row A: the custom menu (not the WebKit menu).
guard let rowA = all().first(where: { role($0) == kAXRowRole as String && label($0) == "Title A" }) else { dump(); fail("row A") }
let shown = AXUIElementPerformAction(rowA, kAXShowMenuAction as CFString)
expect("custom menu for Title A after AXShowMenu (\(shown.rawValue))") { find(kAXMenuRole as String, { $0.contains("Actions for Title A") }) != nil }
guard find(kAXMenuItemRole as String, { $0.hasPrefix("Reload") }) == nil else { fail("the WebKit Reload item appeared") }
print("Context menu on a row: custom menu, no Reload item")

// 4. Fork from the menu: the dialog, the task through the AX value, Confirm.
press(kAXMenuItemRole as String, "Fork…") { $0.hasPrefix("Fork") }
expect("Fork dialog") { find(kAXStaticTextRole as String, { $0.contains("Fork “Title A”") }) != nil || all().contains { label($0).contains("Fork “Title A”") } }
guard let area = all().first(where: { role($0) == kAXTextAreaRole as String }) else { dump(); fail("task field") }
let set = AXUIElementSetAttributeValue(area, kAXValueAttribute as CFString, "fixture task" as CFTypeRef)
guard set == .success else { fail("cannot set the task through AX (\(set.rawValue))") }
expect("Fork confirm enabled") {
    guard let b = find(kAXButtonRole as String, { $0 == "Fork" }) else { return false }
    return (attr(b, kAXEnabledAttribute) as Bool?) == true
}
press(kAXButtonRole as String, "Fork confirm") { $0 == "Fork" }
expect("Fork result in the status line") { all().contains { label($0).contains("Forked to T-00000005") } }
print("Fork dialog: task entered through AX, confirmed, status \"Forked to …\"")

// 5. Archive view: an archived row offers Unarchive.
press(kAXRadioButtonRole as String, "Archive tab") { $0 == "Archive" }
expect("archived row Z with Unarchive") { find(kAXButtonRole as String, { $0 == "Unarchive Title Z" }) != nil }
print("Archive: Title Z with the Unarchive action")

// 6. Pixels (fake data): the archived row's dot is the archive grey, not the idle green.
let windows = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
guard let wid = windows.first(where: {
    ($0[kCGWindowOwnerPID as String] as? Int32) == app.processIdentifier && ($0[kCGWindowLayer as String] as? Int) == 0
        && (($0[kCGWindowBounds as String] as? NSDictionary).flatMap { CGRect(dictionaryRepresentation: $0 as CFDictionary) }?.width ?? 0) == 720
})?[kCGWindowNumber as String] as? CGWindowID else { fail("no test window for the screenshot") }
usleep(400_000)
let shotPath = ProcessInfo.processInfo.environment["UMA_TABLE_SHOT"] ?? NSTemporaryDirectory() + "uma-table-archive.png"
let shot = Process()
shot.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
shot.arguments = ["-x", "-o", "-l\(wid)", shotPath]
try shot.run()
shot.waitUntilExit()
guard let image = NSImage(contentsOfFile: shotPath), let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil),
      let data = cg.dataProvider?.data, let bytes = CFDataGetBytePtr(data) else { fail("cannot read the screenshot") }
let (w, h, bpr) = (cg.width, cg.height, cg.bytesPerRow)
func near(_ x: Int, _ y: Int, _ r: Int, _ g: Int, _ b: Int, _ tol: Int) -> Bool {
    let o = y * bpr + x * 4
    return abs(Int(bytes[o]) - r) <= tol && abs(Int(bytes[o + 1]) - g) <= tol && abs(Int(bytes[o + 2]) - b) <= tol
}
var grey = 0, green = 0
for y in stride(from: h * 20 / 100, to: h * 40 / 100, by: 1) {
    for x in stride(from: 0, to: w / 4, by: 1) {
        if near(x, y, 0x7d, 0x85, 0x90, 10) { grey += 1 }
        if near(x, y, 0x8f, 0xb4, 0x7a, 18) { green += 1 }
    }
}
print("Archive pixels (left quarter, first rows): archive-grey \(grey), idle-green \(green)")
guard grey > 10, green == 0 else { fail("the archived row does not have the grey archive dot") }
app.terminate()
