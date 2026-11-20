// Live Graph tab check, driven by tests/graph-live.sh. Targeted AX only: no global
// input, and the app runs in the no-focus test seam. Fake data only.
// Usage: graph-live <app-binary>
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

guard AXIsProcessTrusted() else { fail("Grant Accessibility access to the test terminal.") }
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

func all() -> [AXUIElement] { descendants(ax, 16) }
func dump() {
    for e in all() {
        let r: String = attr(e, kAXRoleAttribute) ?? "?"
        let l = label(e)
        if r != "AXGroup" || !l.isEmpty { FileHandle.standardError.write(Data("  \(r) \"\(l.prefix(90))\"\n".utf8)) }
    }
}
func press(_ needle: String, _ role: String) {
    let find = { all().first { (attr($0, kAXRoleAttribute) as String?) == role && label($0).contains(needle) } }
    guard until(10, { find() != nil }), let e = find() else { dump(); fail("No \(role): \(needle)") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(needle)") }
}
func summary() -> String? { all().map(label).first { $0.contains("Graph: ") } }
func texts() -> [String] {
    all().filter { (attr($0, kAXRoleAttribute) as String?) == kAXStaticTextRole as String }.map(label)
}

let expectedSummary = "Graph: 6 threads, 5 links"
let expectedLinks = [
    "Title A → Title B (Amp parent)",
    "Title A → Title C (local link)",
    "Title A → Title D (Amp parent and local link)",
    "Title A → Title F (Amp parent)",
    "Title C → Title F (local link)",
]

// The tree is up; the graph is not mounted before the first Graph tab open.
guard until(15, { all().contains { label($0).hasPrefix("Title A ") } }) else { dump(); fail("The tree did not render") }
guard summary() == nil else { fail("The graph was mounted before the Graph tab opened") }
print("Before Graph tab: no graph mounted")

for round in 1...2 {
    press("Graph", kAXRadioButtonRole as String)
    let start = now()
    guard until(15, { summary() != nil }) else { dump(); fail("Round \(round): the graph did not render") }
    let ms = now() - start
    guard let s = summary(), s.contains(expectedSummary) else { dump(); fail("Round \(round): wrong summary: \(summary() ?? "none")") }
    // WebKit exposes a list item text with its bullet ("• "): remove the list marker.
    let shown = texts().map { $0.trimmingCharacters(in: .whitespaces) }
        .map { $0.hasPrefix("• ") ? String($0.dropFirst(2)) : $0 }
    let links = shown.filter { $0.contains("→") }.sorted()
    guard links == expectedLinks.sorted() else { dump(); fail("Round \(round): wrong links: \(links)") }
    guard !shown.contains(where: { $0.contains("Title Z") }) else { fail("Round \(round): archived thread Z is in the graph") }
    print(String(format: "Round %d: %@ rendered after %.0f ms; links: %d of %d as expected", round, expectedSummary, ms, links.count, expectedLinks.count))
    press("Threads", kAXRadioButtonRole as String)
    guard until(10, { summary() == nil }) else { fail("Round \(round): the graph stayed mounted after leaving the tab") }
}
print("Graph unmounts on tab change and mounts again")
app.terminate()
