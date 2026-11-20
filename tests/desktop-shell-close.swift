// Close-path stress test for the desktop shell. Usage: close-test <app-binary> <cycles>
// It posts no global input and does not take the focus:
// - the app runs with UMA_SHELL_NO_ACTIVATE=1 and --background,
// - show = SIGUSR1 to the app PID: a test-mode seam that runs the native `show()`.
//   (A reopen Apple event would need Automation consent from the operator.)
// - close = a targeted AXPress on the window's close button (the route of the GUI test).
// Each cycle requires: the window hides within 2 s and stays hidden for 500 ms.
import AppKit
import ApplicationServices

func now() -> Double { Double(clock_gettime_nsec_np(CLOCK_UPTIME_RAW)) / 1e6 }
func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data("\(message)\n".utf8))
    exit(1)
}
func until(_ seconds: Double, _ condition: () -> Bool) -> Bool {
    let deadline = now() + seconds * 1000
    repeat {
        if condition() { return true }
        usleep(250)
    } while now() < deadline
    return false
}
func attr<T>(_ item: AXUIElement, _ name: String) -> T? {
    var value: CFTypeRef?
    guard AXUIElementCopyAttributeValue(item, name as CFString, &value) == .success else { return nil }
    return value as? T
}

let binary = CommandLine.arguments[1]
let cycles = Int(CommandLine.arguments[2]) ?? 50
guard AXIsProcessTrusted() else { fail("Grant Accessibility access to the test terminal.") }
// A locked session exposes no window content to AX: skip instead of a misleading failure.
if (CGSessionCopyCurrentDictionary() as? [String: Any])?["CGSSessionScreenIsLocked"] as? Bool == true {
    print("skipped: the macOS session is locked")
    exit(77)
}

let app = Process()
app.executableURL = URL(fileURLWithPath: binary)
app.arguments = ["--background"]
var env = ProcessInfo.processInfo.environment
env["UMA_SHELL_NO_ACTIVATE"] = "1"
app.environment = env
let stderrPipe = Pipe()
app.standardError = stderrPipe
try app.run()
// The default action of SIGUSR1 ends the process: wait until the app installed its handler.
var stderrText = ""
let readyDeadline = now() + 10_000
while !stderrText.contains("up-me-amp: test mode ready") {
    let chunk = stderrPipe.fileHandleForReading.availableData
    if chunk.isEmpty || now() > readyDeadline { break }
    stderrText += String(decoding: chunk, as: UTF8.self)
}
let pid = app.processIdentifier
guard stderrText.contains("up-me-amp: test mode ready") else { fail("The app did not report test mode ready") }
func stopApp() { if app.isRunning { app.terminate(); app.waitUntilExit() } }
atexit { if app.isRunning { kill(pid, SIGKILL) } }
let ax = AXUIElementCreateApplication(pid)
let systemWide = AXUIElementCreateSystemWide()
func focusedPID() -> pid_t? {
    guard let focused: AXUIElement = attr(systemWide, kAXFocusedApplicationAttribute) else { return nil }
    var p: pid_t = 0
    return AXUIElementGetPid(focused, &p) == .success ? p : nil
}

// The main window is the 720x480 window of this PID; the app also owns hidden helper windows.
func mainWindowID() -> CGWindowID? {
    let all = CGWindowListCopyWindowInfo([.optionAll], kCGNullWindowID) as? [[String: Any]] ?? []
    return all.first {
        guard ($0[kCGWindowOwnerPID as String] as? Int32) == pid, ($0[kCGWindowLayer as String] as? Int) == 0,
              let b = ($0[kCGWindowBounds as String] as? NSDictionary).flatMap({ CGRect(dictionaryRepresentation: $0 as CFDictionary) })
        else { return false }
        return b.width == 720 && b.height >= 480 && b.height <= 540
    }?[kCGWindowNumber as String] as? CGWindowID
}
var windowID: CGWindowID = 0
func visible() -> Bool {
    if windowID == 0 {
        guard let found = mainWindowID() else { return false }
        windowID = found
    }
    let info = CGWindowListCopyWindowInfo([.optionIncludingWindow], windowID) as? [[String: Any]] ?? []
    return (info.first?[kCGWindowIsOnscreen as String] as? Bool) == true
}

func showWindow() {
    if kill(pid, SIGUSR1) != 0 { stopApp(); fail("Could not signal the app") }
}

guard until(10, { NSRunningApplication(processIdentifier: pid)?.isFinishedLaunching == true }) else {
    stopApp(); fail("The app did not finish launch")
}
if visible() { stopApp(); fail("The --background instance opened a window") }

var hideMs: [Double] = []
var failures: [String] = []
for cycle in 1...cycles {
    showWindow()
    guard until(2, visible) else { failures.append("cycle \(cycle): show did not show"); continue }
    if focusedPID() == pid { stopApp(); fail("cycle \(cycle): the test app took the focus") }
    let windows: [AXUIElement] = attr(ax, kAXWindowsAttribute) ?? []
    guard let window = windows.first, let close: AXUIElement = attr(window, kAXCloseButtonAttribute) else {
        failures.append("cycle \(cycle): no AX close button (windows: \(windows.count))"); continue
    }
    let start = now()
    let press = AXUIElementPerformAction(close, kAXPressAction as CFString)
    guard press == .success else { failures.append("cycle \(cycle): AXPress failed: \(press.rawValue)"); continue }
    guard until(2, { !visible() }) else {
        failures.append("cycle \(cycle): close did not hide within 2 s")
        // Recover for the next cycle without input: a second targeted press.
        _ = AXUIElementPerformAction(close, kAXPressAction as CFString)
        _ = until(2, { !visible() })
        continue
    }
    hideMs.append(now() - start)
    if until(0.5, visible) { failures.append("cycle \(cycle): window showed again after the close") }
    guard app.isRunning else { fail("cycle \(cycle): close quit the app") }
}
stopApp()
let sorted = hideMs.sorted()
if !sorted.isEmpty {
    print(String(format: "Close: %d of %d cycles hid and stayed hidden; hide min=%.1f median=%.1f max=%.1f ms",
                 sorted.count - failures.filter { $0.contains("showed again") }.count, cycles,
                 sorted.first!, sorted[sorted.count / 2], sorted.last!))
}
print("Focus: the test app never took the focus")
if !failures.isEmpty {
    for f in failures { FileHandle.standardError.write(Data("\(f)\n".utf8)) }
    fail("Close failures: \(failures.count) of \(cycles)")
}
