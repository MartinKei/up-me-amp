// Live check of the production "Open in Amp" route against the real Amp desktop app.
// Driven by tests/amp-open-live.sh. Privacy: it never prints thread titles or IDs.
// It compares the title of the Amp window with the expected title in memory and
// prints only the labels A and B, yes or no, and timings.
// Input: targeted AX on the up-me-amp test app (row select, button press) only; the
// app then runs `/usr/bin/open -a Amp <thread URL>`. No global HID input.
// Usage: amp-open-live <up-me-amp-binary>   (env: UMA_TITLE_A, UMA_TITLE_B)
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String, _ code: Int32 = 1) -> Never {
    FileHandle.standardError.write(Data("\(m)\n".utf8))
    exit(code)
}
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

let binary = CommandLine.arguments[1]
let env = ProcessInfo.processInfo.environment
guard let titleA = env["UMA_TITLE_A"], let titleB = env["UMA_TITLE_B"], !titleA.isEmpty, !titleB.isEmpty else {
    fail("UMA_TITLE_A and UMA_TITLE_B are required")
}
guard titleA != titleB else { fail("A and B must be distinct threads with distinct titles") }
let titles = ["A": titleA, "B": titleB]
guard AXIsProcessTrusted() else { fail("Grant Accessibility access to the test terminal.") }

// Amp desktop app.
let ampID = "com.ampcode.amp.macos"
func ampApp() -> NSRunningApplication? {
    NSRunningApplication.runningApplications(withBundleIdentifier: ampID).first { !$0.isTerminated }
}
/// The title of the Amp window that shows the thread (focused, else main, else first).
func ampTitle() -> String? {
    guard let amp = ampApp() else { return nil }
    let ax = AXUIElementCreateApplication(amp.processIdentifier)
    for name in [kAXFocusedWindowAttribute, kAXMainWindowAttribute] {
        if let w: AXUIElement = attr(ax, name), let t: String = attr(w, kAXTitleAttribute), !t.isEmpty { return t }
    }
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    return windows.compactMap { attr($0, kAXTitleAttribute) as String? }.first { !$0.isEmpty }
}

// The up-me-amp test app: real commands and real `open`; the test seam only keeps it
// from taking the focus and lets the test show the window (SIGUSR1).
let app = Process()
app.executableURL = URL(fileURLWithPath: binary)
app.arguments = ["--background"]
var appEnv = env
appEnv["UMA_SHELL_NO_ACTIVATE"] = "1"
appEnv.removeValue(forKey: "UMA_OPEN_BIN")
appEnv.removeValue(forKey: "UMA_TITLE_A")
appEnv.removeValue(forKey: "UMA_TITLE_B")
app.environment = appEnv
let errPipe = Pipe()
app.standardError = errPipe
try app.run()
atexit { if app.isRunning { app.terminate() } }
var text = ""
while !text.contains("up-me-amp: test mode ready") {
    let chunk = errPipe.fileHandleForReading.availableData
    if chunk.isEmpty { fail("The up-me-amp app did not report test mode ready") }
    text += String(decoding: chunk, as: UTF8.self)
}
let uma = AXUIElementCreateApplication(app.processIdentifier)
kill(app.processIdentifier, SIGUSR1)

let rowRole = kAXCheckBoxRole as String  // thread rows are toggle buttons
func find(_ needle: String, _ role: String) -> AXUIElement? {
    descendants(uma, 14).first {
        guard (attr($0, kAXRoleAttribute) as String?) == role else { return false }
        // A row label is "<title> <meta>": match the whole title as a prefix, so one
        // title that contains another cannot select the wrong row.
        return role == rowRole ? label($0).hasPrefix(needle + " ") : label($0).contains(needle)
    }
}
func press(_ needle: String, _ role: String, _ name: String) {
    guard until(15, { find(needle, role) != nil }), let e = find(needle, role) else { fail("No \(name) in the up-me-amp app") }
    guard AXUIElementPerformAction(e, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(name)") }
}
func select(_ key: String) {
    // A row toggles: press it only when it is not selected yet.
    guard until(15, { find(titles[key]!, rowRole) != nil }) else { fail("No row for thread \(key)") }
    let row = find(titles[key]!, rowRole)!
    if (attr(row, kAXValueAttribute) as NSNumber?)?.intValue != 1 {
        press(titles[key]!, rowRole, "row \(key)")
    }
}

/// Opens thread `key` through the production route and waits until Amp shows it.
func openAndObserve(_ key: String, phase: String) {
    select(key)
    let start = now()
    press("Open in Amp", kAXButtonRole as String, "Open in Amp button")
    let shown = until(45) { ampTitle() == titles[key] }
    let ms = now() - start
    let actual = ampTitle()
    let other = titles.first { $0.value == actual && $0.key != key }?.key
    guard shown else {
        fail("\(phase): Amp did not show thread \(key) within 45 s (Amp window shows \(other.map { "thread \($0)" } ?? (actual == nil ? "no window" : "another title")))")
    }
    print(String(format: "%@: Amp shows thread %@ (title match: yes) after %.0f ms", phase, key, ms))
}

// Cold: quit Amp gracefully first. Never force: a refusal or a prompt stops the test.
if let amp = ampApp() {
    print("Amp was running: quitting it gracefully")
    _ = amp.terminate()
    guard until(30, { ampApp() == nil }) else {
        fail("Amp did not quit within 30 s (refusal, prompt, or unsaved work). Stopped; Amp was not forced.", 4)
    }
}
openAndObserve("A", phase: "Cold start (Amp closed)")
openAndObserve("B", phase: "Warm (Amp running)")
openAndObserve("A", phase: "Warm again (Amp running)")
print("Distinct threads: A and B have different titles and Amp showed each one")
app.terminate()
