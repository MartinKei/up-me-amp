// Live Graph tab check, driven by tests/graph-live.sh. Targeted AX only inside the test
// app's window: no global input, no focus (test seam). Fake data only.
// Usage: graph-live <app-binary> <screenshot-path>
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String) -> Never { FileHandle.standardError.write(Data("GRAPH FAIL: \(m)\n".utf8)); exit(1) }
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
let shotPath = CommandLine.arguments[2]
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
let ax = AXUIElementCreateApplication(app.processIdentifier)
kill(app.processIdentifier, SIGUSR1)

func window() -> AXUIElement? {
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    return windows.first { (attr($0, kAXTitleAttribute) as String?) == "up-me-amp" }
}
func all() -> [AXUIElement] { window().map { descendants($0, 20) } ?? [] }
func role(_ e: AXUIElement) -> String { attr(e, kAXRoleAttribute) ?? "" }
func dump() {
    for e in all() where role(e) != "AXGroup" || !label(e).isEmpty {
        FileHandle.standardError.write(Data("  \(role(e)) \"\(label(e).prefix(90))\"\n".utf8))
    }
}
func find(_ r: String, _ match: (String) -> Bool) -> AXUIElement? { all().first { role($0) == r && match(label($0)) } }
func press(_ r: String, _ name: String, _ match: @escaping (String) -> Bool) {
    guard until(10, { find(r, match) != nil }), let e = find(r, match) else { dump(); fail("no \(r): \(name)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
func expect(_ what: String, _ c: @escaping () -> Bool) { guard until(15, c) else { dump(); fail(what) } }
func summary() -> String? { all().map(label).first { $0.hasPrefix("Graph: ") } }
func frame(_ e: AXUIElement) -> CGRect {
    var p = CGPoint.zero, s = CGSize.zero
    if let v: AXValue = attr(e, kAXPositionAttribute) { AXValueGetValue(v, .cgPoint, &p) }
    if let v: AXValue = attr(e, kAXSizeAttribute) { AXValueGetValue(v, .cgSize, &s) }
    return CGRect(origin: p, size: s)
}
/// Graph cards (tree items) in document order: label, level, frame.
func cards() -> [(String, Int, CGRect)] {
    all().filter { role($0) == kAXRowRole as String }.compactMap { r in
        let l = label(r)
        guard l.hasPrefix("Title ") else { return nil }
        let level: NSNumber? = attr(r, "AXDisclosureLevel")
        return (l, level?.intValue ?? -1, frame(r))
    }
}
func radio(_ name: String) -> Bool { find(kAXRadioButtonRole as String, { $0 == name }).flatMap { attr($0, kAXValueAttribute) as NSNumber? }?.intValue == 1 }

/// Share of pixels in the graph area close to a color.
func share(_ hex: Int, _ tol: Int = 10) -> Double {
    let (r, g, b) = ((hex >> 16) & 0xff, (hex >> 8) & 0xff, hex & 0xff)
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
    for y in stride(from: h * 15 / 100, to: h * 90 / 100, by: 2) {
        for x in stride(from: 0, to: w, by: 2) {
            let o = y * bpr + x * 4
            total += 1
            if abs(Int(bytes[o]) - r) <= tol && abs(Int(bytes[o + 1]) - g) <= tol && abs(Int(bytes[o + 2]) - b) <= tol { hit += 1 }
        }
    }
    return Double(hit) / Double(max(total, 1))
}

let long = "Title L is a long thread title that must wrap inside its graph card and stay complete"
let expectedSummary = "Graph: 6 threads, 5 links"
let expectedLinks = [
    "Title A → Title B (Amp parent)",
    "Title A → Title C (local link)",
    "Title A → Title D (Amp parent and local link)",
    "Title A → Title F (Amp parent)",
    "Title C → Title F (local link, second parent)",
]

// The fixture threads have no known creator: choose All explicitly (own test storage).
// aria-pressed: WebKit exposes Mine and All as toggle buttons (AXCheckBox).
press(kAXCheckBoxRole as String, "All") { $0 == "All" }
expect("the table rendered") { all().contains { label($0) == "Title A" } }
guard summary() == nil else { fail("the graph was mounted before the Graph tab opened") }
print("Before the Graph tab: no graph mounted")

// 1. Cards: a tree layout with lanes, primary parents, the full wrapped title, the path.
press(kAXRadioButtonRole as String, "Graph tab") { $0 == "Graph" }
expect("summary \(expectedSummary); got \(summary() ?? "none")") { summary() == expectedSummary }
let order = ["Title A@0", "Title B@1", "Title C@1", "Title D@1", "Title F@1", "\(long)@0"]
expect("cards in tree order; got \(cards().map { "\($0.0)@\($0.1)" })") { cards().map { "\($0.0)@\($0.1)" } == order }
let c = cards()
let (a, b, l) = (c[0].2, c[1].2, c[5].2)
guard b.minX >= a.maxX + 20 else { fail("the child lane is not right of the parent lane: \(a) \(b)") }
for i in 1..<c.count where c[i].2.minY < c[i - 1].2.maxY { fail("cards overlap: \(c[i - 1].0) and \(c[i].0)") }
guard l.height > a.height + 8, abs(l.width - a.width) < 1 else { fail("the long title does not wrap in a card of the same width: \(a) \(l)") }
guard all().contains(where: { role($0) == kAXStaticTextRole as String && label($0) == "/work/repo" }) else { dump(); fail("the card shows no path") }
print(String(format: "Cards: %d in tree order; child lane +%.0f px; long title wraps (%.0f px vs %.0f px); path /work/repo", c.count, b.minX - a.minX, l.height, a.height))

// 2. Links: every link listed, the second parent of F kept.
let shown = all().filter { role($0) == kAXStaticTextRole as String }.map(label)
    .map { $0.hasPrefix("• ") ? String($0.dropFirst(2)) : $0 }
let links = shown.filter { $0.contains("→") }.sorted()
guard links == expectedLinks.sorted() else { dump(); fail("wrong links: \(links)") }
guard !shown.contains(where: { $0.contains("Title Z") }) else { fail("the archived thread Z is in the graph") }
print("Links: \(links.count) listed, incl. Title C → Title F as a second parent")

// 3. The shared menu on a card (AXShowMenu), no Reload; Fork… opens the shared dialog.
guard let cardA = all().first(where: { role($0) == kAXRowRole as String && label($0) == "Title A" }) else { fail("card A") }
let shownMenu = AXUIElementPerformAction(cardA, kAXShowMenuAction as CFString)
expect("custom menu for Title A (\(shownMenu.rawValue))") { find(kAXMenuRole as String, { $0.contains("Actions for Title A") }) != nil }
guard find(kAXMenuItemRole as String, { $0.hasPrefix("Reload") }) == nil else { fail("the WebKit Reload item appeared") }
let items = all().filter { role($0) == kAXMenuItemRole as String }.map(label)
press(kAXMenuItemRole as String, "Fork…") { $0.hasPrefix("Fork") }
expect("Fork dialog") { all().contains { label($0).contains("Fork “Title A”") } }
press(kAXButtonRole as String, "Cancel") { $0 == "Cancel" }
expect("dialog closed") { !all().contains { label($0).contains("Fork “Title A”") } }
print("Card menu: \(items.count) items, no Reload; Fork… opens the task dialog; Cancel closes it")

// 4. Theme: connectors and canvas follow the palette (Dark, then Light).
func setTheme(_ name: String) {
    press(kAXButtonRole as String, "Settings") { $0 == "Settings" }
    press(kAXRadioButtonRole as String, name) { $0 == name }
    expect("\(name) selected") { radio(name) }
    press(kAXButtonRole as String, "Done") { $0 == "Done" }
    expect("graph back after Settings") { summary() == expectedSummary }
}
setTheme("Dark")
let dark = (bg: share(0x1f2227, 4), amp: share(0x7f9fd4, 24), local: share(0xc8a96e, 24))
setTheme("Light")
let light = (bg: share(0xf6f7f9, 4), amp: share(0x3a68b8, 24), local: share(0x8a5f10, 24))
print(String(format: "Dark: background %.0f%%, Amp links %.2f%%, local links %.2f%%", dark.bg * 100, dark.amp * 100, dark.local * 100))
print(String(format: "Light: background %.0f%%, Amp links %.2f%%, local links %.2f%%", light.bg * 100, light.amp * 100, light.local * 100))
guard dark.bg > 0.3, light.bg > 0.3, dark.amp > 0.0003, light.amp > 0.0003, dark.local > 0.0002, light.local > 0.0002 else {
    fail("the graph does not follow the theme palette")
}

if let keep = ProcessInfo.processInfo.environment["UMA_GRAPH_SHOT"] {
    try? FileManager.default.removeItem(atPath: keep)
    try? FileManager.default.copyItem(atPath: shotPath, toPath: keep)
}

// 5. Zoom (AXPress on the buttons = their click path): cards scale, clamps, reset.
func zoomLabel() -> String? { all().map(label).first { $0.hasPrefix("Reset zoom (now ") } }
func cardWidth(_ name: String) -> CGFloat { cards().first { $0.0 == name }?.2.width ?? 0 }
func enabled(_ name: String) -> Bool { find(kAXButtonRole as String, { $0 == name }).flatMap { attr($0, kAXEnabledAttribute) as Bool? } ?? false }
expect("zoom toolbar at 100%") { zoomLabel() == "Reset zoom (now 100%)" && enabled("Zoom in") && enabled("Zoom out") }
let w100 = cardWidth("Title A")
press(kAXButtonRole as String, "Zoom in") { $0 == "Zoom in" }
press(kAXButtonRole as String, "Zoom in") { $0 == "Zoom in" }
expect("120%; got \(zoomLabel() ?? "none")") { zoomLabel() == "Reset zoom (now 120%)" }
expect("card A scaled to 120%: \(cardWidth("Title A")) vs \(w100)") { abs(cardWidth("Title A") - w100 * 1.2) < 2 }
print(String(format: "Zoom: 100%% -> 120%%; card width %.0f -> %.0f px", w100, cardWidth("Title A")))

// A sync update keeps the zoom and the cards: the fake Amp now reports a new title for B,
// and Sync runs the real sync path (fixture files next to the cache).
let fixtureDir = (ProcessInfo.processInfo.environment["UMA_DB"]! as NSString).deletingLastPathComponent
for name in ["all.json", "active.json"] {
    let path = "\(fixtureDir)/\(name)"
    let old = try! String(contentsOfFile: path, encoding: .utf8)
    guard old.contains("\"Title B\"") else { fail("fixture \(name) has no Title B") }
    try! old.replacingOccurrences(of: "\"Title B\"", with: "\"Title B renamed\"").write(toFile: path, atomically: true, encoding: .utf8)
}
press(kAXButtonRole as String, "Sync") { $0 == "Sync" }
expect("the sync shows Title B renamed") { cards().contains { $0.0 == "Title B renamed" } }
guard zoomLabel() == "Reset zoom (now 120%)", abs(cardWidth("Title A") - w100 * 1.2) < 2 else { fail("the update changed the zoom: \(zoomLabel() ?? "none")") }
print("Sync (fake Amp, Sync button): Title B renamed is shown; the zoom stays 120%")

// The card menu works at 120%.
var menuResults: [Int32] = []
expect("menu for Title B renamed at 120% (AXShowMenu results \(menuResults))") {
    if find(kAXMenuRole as String, { $0.contains("Actions for Title B renamed") }) != nil { return true }
    guard let cardB = all().first(where: { role($0) == kAXRowRole as String && label($0) == "Title B renamed" }) else { return false }
    menuResults.append(AXUIElementPerformAction(cardB, kAXShowMenuAction as CFString).rawValue)
    usleep(300_000)
    return find(kAXMenuRole as String, { $0.contains("Actions for Title B renamed") }) != nil
}
print("AXShowMenu attempts: \(menuResults.count) (results \(menuResults))")
press(kAXMenuItemRole as String, "Fork…") { $0.hasPrefix("Fork") }
press(kAXButtonRole as String, "Cancel") { $0 == "Cancel" }
print("Card menu at 120%: shown, Fork… dialog, Cancel")

// Clamps: 200% disables Zoom in; 50% disables Zoom out; the percentage button resets.
for _ in 0..<12 where enabled("Zoom in") { press(kAXButtonRole as String, "Zoom in") { $0 == "Zoom in" } }
expect("200%, Zoom in disabled") { zoomLabel() == "Reset zoom (now 200%)" && !enabled("Zoom in") }
press(kAXButtonRole as String, "Reset zoom") { $0.hasPrefix("Reset zoom (now ") }
expect("reset to 100%") { zoomLabel() == "Reset zoom (now 100%)" && abs(cardWidth("Title A") - w100) < 2 }
for _ in 0..<12 where enabled("Zoom out") { press(kAXButtonRole as String, "Zoom out") { $0 == "Zoom out" } }
expect("50%, Zoom out disabled") { zoomLabel() == "Reset zoom (now 50%)" && !enabled("Zoom out") }
expect("card A at 50%") { abs(cardWidth("Title A") - w100 * 0.5) < 2 }
print("Zoom clamps: 200% (Zoom in disabled), reset 100%, 50% (Zoom out disabled)")
for _ in 0..<10 { press(kAXButtonRole as String, "Zoom in") { $0 == "Zoom in" } }
expect("150%") { zoomLabel() == "Reset zoom (now 150%)" }

// 6. Lazy mount: the graph unmounts on a tab change and mounts again, with the same zoom.
for round in 1...2 {
    press(kAXRadioButtonRole as String, "Threads tab") { $0 == "Threads" }
    expect("round \(round): graph unmounted") { summary() == nil }
    press(kAXRadioButtonRole as String, "Graph tab") { $0 == "Graph" }
    expect("round \(round): graph mounted again") { summary() == expectedSummary }
    expect("round \(round): zoom kept at 150%") { zoomLabel() == "Reset zoom (now 150%)" }
}
print("Graph unmounts on a tab change and mounts again; the zoom stays 150%")
app.terminate()
print("GRAPH PASS")
