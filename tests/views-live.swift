// Opt-in live UI check, driven by tests/views-live.sh. Targeted Accessibility only:
// no global input, and the app runs in the no-focus test seam.
// Usage: views-live <app-binary> <scratch-dir> <thread-id>
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ m: String) -> Never { FileHandle.standardError.write(Data("\(m)\n".utf8)); exit(1) }
func until(_ s: Double, _ c: () -> Bool) -> Bool {
    let d = now() + s * 1000
    repeat { if c() { return true }; usleep(20_000) } while now() < d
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

let binary = CommandLine.arguments[1]
let scratch = CommandLine.arguments[2]
let id = CommandLine.arguments[3]
guard AXIsProcessTrusted() else { fail("Grant Accessibility access to the test terminal.") }

let app = Process()
app.executableURL = URL(fileURLWithPath: binary)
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

// HTML <button> is AXButton; role="tab" is AXRadioButton; a thread row is a toggle
// button (aria-pressed), which WebKit exposes as AXCheckBox. The Archive tab and the
// Archive action share their text, so the role selects the right one.
let rowRole = kAXRowRole as String
func elements(_ role: String) -> [AXUIElement] {
    descendants(ax, 14).filter { (attr($0, kAXRoleAttribute) as String?) == role }
}
func button(_ needle: String, _ role: String = kAXButtonRole as String) -> AXUIElement? {
    elements(role).first { label($0).contains(needle) }
}
func press(_ needle: String, _ role: String = kAXButtonRole as String) {
    guard until(10, { button(needle, role) != nil }), let b = button(needle, role) else {
        // Diagnostics: the AX tree of the test app (fake data only).
        for e in descendants(ax, 14) {
            let r: String = attr(e, kAXRoleAttribute) ?? "?"
            let l = label(e)
            if r != "AXGroup" || !l.isEmpty { FileHandle.standardError.write(Data("  \(r) \"\(l.prefix(80))\"\n".utf8)) }
        }
        fail("No \(role): \(needle)")
    }
    guard AXUIElementPerformAction(b, kAXPressAction as CFString) == .success else { fail("AXPress failed: \(needle)") }
}
func log(_ name: String) -> String { (try? String(contentsOfFile: "\(scratch)/\(name)", encoding: .utf8)) ?? "" }

// The test storage is fresh (Mine is the default): choose All explicitly.
press("All", kAXCheckBoxRole as String)
// Open in Amp from the row's icon button.
press("Open Title \(id) in Amp")
let expected = "-a Amp https://ampcode.com/threads/\(id)"
guard until(5, { log("open-calls.log").contains(expected) }) else { fail("open was not called with: \(expected)") }
print("Open in Amp: \(expected)")

// Archive it from the row; the background sync moves it to the Archive view.
press("Archive Title \(id)")
guard until(10, { log("amp-calls.log").contains("threads archive \(id)") }) else { fail("archive was not called") }
press("Archive", kAXRadioButtonRole as String)  // the Archive tab
guard until(15, { button("Title \(id)", rowRole) != nil }) else { fail("The thread did not appear in the Archive view") }
print("Archive: the thread moved to the Archive view")

// Unarchive it from the Archive view; it moves back to the tree.
press("Unarchive Title \(id)")
guard until(10, { log("amp-calls.log").contains("threads archive --unarchive \(id)") }) else { fail("unarchive was not called") }
guard until(15, { button("Title \(id)", rowRole) == nil }) else { fail("The thread stayed in the Archive view") }
press("Threads", kAXRadioButtonRole as String)  // the tree tab
guard until(15, { button("Title \(id)", rowRole) != nil }) else { fail("The thread did not return to the tree") }
print("Unarchive: the thread moved back to the tree")
app.terminate()
