// Tries working inside an application on a real Mac, through the same `HostDispatcher` that FreeSky
// uses, with the requests and input events the core would send. Not part of the application.
//
//   swift run FreeSkyDesktopProbe live <directory>
//   swift run FreeSkyDesktopProbe task <config directory> [--alone] [--aside] [--limit <seconds>] <task>
//
// `live` opens three targets of its own: a native window, a WebKit view, and Chrome with a profile
// that is nobody's. A small application stands in for the user: it is in front, its key window lies
// over the target, and it types all the while. For each action the tool says whether it arrived,
// whether anything of the target showed above the user's window, and whether the user lost a letter.
//
// `task` gives the real core one task with the model of `config.toml` in that directory, never
// FreeSky's own, and prints what happens as JSON lines, without typed text and without pictures. The
// stand-in's window lies over the whole screen and it types, unless `--aside` keeps it small and quiet.
// TextEdit, Calculator and Chrome must not be running: what the task starts of them is closed again.
//
// Run it only on a Mac whose owner is away: it does not start while they are at it, and ends when
// they come back.

import AppKit
import ApplicationServices
import CoreGraphics
import FreeSkyKit
import WebKit

let arguments = CommandLine.arguments
guard arguments.count >= 3, ["live", "task", "keys", "user", "host"].contains(arguments[1]) else {
    print("""
    usage: FreeSkyDesktopProbe live <directory>
           FreeSkyDesktopProbe task <config directory> [--alone] [--limit <seconds>] <task>
    """)
    exit(2)
}
let directory = arguments[2]
let mark: Int64 = 0x4653_5052_4F42_4536

/// Outside of the main actor, so that timers may use them.
enum Notes {
    static func now() -> Double { CFAbsoluteTimeGetCurrent() }

    static func read(_ file: String) -> String {
        (try? String(contentsOfFile: directory + "/" + file, encoding: .utf8)) ?? ""
    }

    static func write(_ file: String, _ text: String) {
        try? text.write(toFile: directory + "/" + file, atomically: true, encoding: .utf8)
    }

    static func append(_ file: String, _ line: String) {
        let path = directory + "/" + file
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        guard let handle = FileHandle(forWritingAtPath: path) else { return }
        handle.seekToEndOfFile()
        handle.write(Data((line + "\n").utf8))
        handle.closeFile()
    }

    /// From the top of the main display, as the window server counts.
    @MainActor static func top(_ y: Double, _ height: Double) -> Double {
        Double(NSScreen.screens[0].frame.height) - y - height
    }
}

/// A page that says in its title what was done to it, so that nothing has to be read off a picture.
let page = #"""
<!doctype html><html><head><meta charset=utf-8><title>FSP|init</title>
<style>body{margin:0;font:14px sans-serif;background:#fff}#b,#t,#s{position:absolute;left:20px}
#b{top:15px;width:140px;height:36px}#t{top:65px;width:200px;height:26px}#s{top:105px;width:140px;height:28px}</style></head><body>
<button id=b>FSPButton</button><input id=t><select id=s><option>alpha<option>beta<option>gamma</select>
<script>
let nb=0,fr=0,fps=0,last=performance.now();
b.onclick=()=>nb++;
function raf(){fr++;requestAnimationFrame(raf)}requestAnimationFrame(raf);
setInterval(()=>{const n=performance.now();fps=Math.round(fr*1000/(n-last));fr=0;last=n;
document.title='FSP|b='+nb+'|n='+t.value.length+'|a='+(/^a*$/.test(t.value)?1:0)+'|s='+s.value+'|fps='+fps+'|vis='+document.visibilityState+'|'},250);
</script></body></html>
"""#

// MARK: The targets that are the tool's own

final class Flipped: NSView { override var isFlipped: Bool { true } }

/// A window to work in: native controls, or the page in a WebKit view. It does what it is told through
/// a file: move, come forward by itself, close, or cover something as a window of a third application.
@MainActor
final class Host: NSObject, NSApplicationDelegate {
    let kind: String
    var window: NSWindow!, web: WKWebView?, field: NSTextField?, pop: NSPopUpButton?
    var shield: NSWindow?
    var count = 0, title = "", done = 0

    init(kind: String) { self.kind = kind }
    @objc func pressed() { count += 1 }

    func applicationDidFinishLaunching(_ note: Notification) {
        let x: Double = kind == "native" ? 1380 : 940
        window = NSWindow(
            contentRect: NSRect(x: x, y: Notes.top(640, 250), width: 400, height: 250), styleMask: [.titled, .closable],
            backing: .buffered, defer: false
        )
        window.title = "FSP-\(kind)"
        window.isReleasedWhenClosed = false
        if kind == "native" {
            let view = Flipped(frame: NSRect(x: 0, y: 0, width: 400, height: 250))
            window.contentView = view
            let button = NSButton(title: "FSPButton", target: self, action: #selector(pressed))
            button.frame = NSRect(x: 20, y: 15, width: 140, height: 32)
            view.addSubview(button)
            let field = NSTextField(frame: NSRect(x: 20, y: 62, width: 200, height: 24))
            view.addSubview(field)
            self.field = field
            let pop = NSPopUpButton(frame: NSRect(x: 20, y: 105, width: 140, height: 26))
            pop.addItems(withTitles: ["alpha", "beta", "gamma"])
            view.addSubview(pop)
            self.pop = pop
        } else {
            let web = WKWebView(frame: NSRect(x: 0, y: 0, width: 400, height: 250))
            window.contentView = web
            web.loadFileURL(URL(fileURLWithPath: directory + "/page.html"), allowingReadAccessTo: URL(fileURLWithPath: directory))
            self.web = web
        }
        window.orderFrontRegardless()
        let began = Notes.now()
        let tick = Timer(timeInterval: 0.04, repeats: true) { [self] _ in
            MainActor.assumeIsolated {
                web?.evaluateJavaScript("document.title") { [self] result, _ in MainActor.assumeIsolated { title = result as? String ?? "" } }
                let text = field?.stringValue ?? ""
                let state = kind == "native"
                    ? "FSP|b=\(count)|n=\(text.count)|a=\(text.allSatisfy { $0 == "a" } ? 1 : 0)|s=\(pop?.titleOfSelectedItem ?? "")|"
                    : title
                Notes.write("host-\(kind)-state", "\(state)\n\(shield?.windowNumber ?? 0)")
                if Notes.now() - began > 300 { exit(0) }
                let commands = Notes.read("host-\(kind)-command").split(separator: "\n")
                for command in commands.dropFirst(done) { obey(String(command)) }
                done = commands.count
            }
        }
        // Also while a menu is open.
        RunLoop.main.add(tick, forMode: .common)
    }

    func obey(_ command: String) {
        let words = command.split(separator: " ").map(String.init)
        let numbers = words.dropFirst().compactMap(Double.init)
        switch words.first {
                case "move": window.setFrameOrigin(NSPoint(x: window.frame.minX + numbers[0], y: window.frame.minY - numbers[1]))
                case "activate": NSApp.activate(ignoringOtherApps: true)
                case "close": window.close()
                case "clear":
                    field?.stringValue = ""
                    web?.evaluateJavaScript("t.value=''", completionHandler: nil)
                case "shield":
                    let frame = NSRect(x: numbers[0], y: Notes.top(numbers[1], numbers[3]), width: numbers[2], height: numbers[3])
                    if shield == nil {
                        let made = NSWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: false)
                        made.isOpaque = true
                        made.backgroundColor = .darkGray
                        made.isReleasedWhenClosed = false
                        shield = made
                    }
                    shield?.setFrame(frame, display: true)
                    shield?.orderFrontRegardless()
                case "unshield": shield?.orderOut(nil)
                default: break
                }
    }
}

/// The stand-in for the user: really in front, with a key window, typing.
@MainActor
final class User: NSObject, NSApplicationDelegate {
    /// The letter it types. Counted, and never let into the field.
    static let letter: UInt16 = 38
    var window: NSWindow!
    var f19 = 0, foreign = 0, sent = 0, arrived = 0, held = 0, done = 0
    var typing = false, leaving = false

    func applicationDidFinishLaunching(_ note: Notification) {
        window = NSWindow(
            contentRect: NSRect(x: 60, y: Notes.top(120, 320), width: 420, height: 320), styleMask: [.titled],
            backing: .buffered, defer: false
        )
        window.title = "FreeSky probe: stands in for you (closes by itself)"
        let field = NSTextField(frame: NSRect(x: 10, y: 20, width: 300, height: 24))
        window.contentView?.addSubview(field)
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown]) { [self] event in
            if event.keyCode == 80 {
                f19 += 1
                return nil
            }
            if event.keyCode == Self.letter, event.cgEvent?.getIntegerValueField(.eventSourceUserData) == mark {
                arrived += 1
                return nil
            }
            // Counted, never read.
            if event.cgEvent?.getIntegerValueField(.eventSourceUserData) != mark { foreign += 1 }
            return event
        }
        var was = true
        Timer.scheduledTimer(withTimeInterval: 0.002, repeats: true) { [self] _ in
            MainActor.assumeIsolated {
                let isNow = NSApp.isActive && window.isKeyWindow
                if isNow != was {
                    was = isNow
                    Notes.append("user-events", (isNow ? "become " : "resign ") + String(format: "%.3f", Notes.now()))
                }
            }
        }
        // Somebody who types: five letters a second, only into its own window.
        Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [self] _ in
            MainActor.assumeIsolated {
                guard typing else { return }
                guard NSApp.isActive, window.isKeyWindow else { held += 1; return }
                let source = CGEventSource(stateID: .hidSystemState)
                for down in [true, false] {
                    let event = CGEvent(keyboardEventSource: source, virtualKey: Self.letter, keyDown: down)
                    event?.flags = []
                    event?.setIntegerValueField(.eventSourceUserData, value: mark)
                    event?.post(tap: .cghidEventTap)
                }
                sent += 1
            }
        }
        let began = Notes.now()
        Timer.scheduledTimer(withTimeInterval: 0.02, repeats: true) { [self] _ in
            MainActor.assumeIsolated {
                Notes.write("user-state", "\(NSApp.isActive) \(window.isKeyWindow) \(f19) \(foreign) \(sent) \(arrived) \(held) \(window.windowNumber)")
                if Notes.now() - began > 400 { exit(0) }
                let commands = Notes.read("user-command").split(separator: "\n")
                for command in commands.dropFirst(done) { obey(String(command)) }
                done = commands.count
            }
        }
    }

    func obey(_ command: String) {
        let words = command.split(separator: " ").map(String.init)
                switch words.first {
                case "type": typing = words.last == "on"
                case "cover":
                    let n = words.dropFirst().compactMap(Double.init)
                    window.setFrame(NSRect(x: n[0], y: Notes.top(n[1], n[3]), width: n[2], height: n[3]), display: true)
                    NSApp.activate(ignoringOtherApps: true)
                    window.makeKeyAndOrderFront(nil)
                case "quit":
                    leaving = true
                    // The front place goes back to who had it, if that still runs. Never by opening it.
                    if let pid = Int32(words.last ?? ""), let previous = NSRunningApplication(processIdentifier: pid),
                       !previous.isTerminated {
                        NSApp.yieldActivation(to: previous)
                        previous.activate()
                    }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { exit(0) }
                default: break
                }
    }
}

// MARK: The driver

struct Failure: Error, CustomStringConvertible {
    let description: String
}

final class NoAudio: AudioBackend, @unchecked Sendable {
    func startInput(rate: UInt32, onSamples: @escaping @Sendable ([Int16]) -> Void) async throws {}
    func stopInput() async {}
    func play(rate: UInt32, samples: [Int16]) throws {}
    func stopPlayback() async -> UInt32 { 0 }
}

final class Frames: @unchecked Sendable {
    private let lock = NSLock()
    private var newest: CapturedFrame?
    private var number = 0
    func take(_ frame: CapturedFrame) { lock.withLock { newest = frame; number += 1 } }
    func forget() { lock.withLock { newest = nil; number = 0 } }
    var count: Int { lock.withLock { number } }
    var last: CapturedFrame? { lock.withLock { newest } }
}

struct Listed {
    let id: UInt32, pid: Int32, layer: Int
    let bounds: CGRect
}

func listed(_ option: CGWindowListOption = .optionOnScreenOnly) -> [Listed] {
    (CGWindowListCopyWindowInfo(option, kCGNullWindowID) as? [[String: Any]] ?? []).compactMap { entry in
        guard let id = entry[kCGWindowNumber as String] as? UInt32, let pid = entry[kCGWindowOwnerPID as String] as? Int32,
              let frame = entry[kCGWindowBounds as String] as? NSDictionary,
              let bounds = CGRect(dictionaryRepresentation: frame) else {
            return nil
        }
        return Listed(id: id, pid: pid, layer: entry[kCGWindowLayer as String] as? Int ?? 0, bounds: bounds)
    }
}

func mouseIdle() -> Double {
    [CGEventType.mouseMoved, .leftMouseDown, .rightMouseDown, .scrollWheel, .leftMouseDragged]
        .map { CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: $0) }.min() ?? 0
}

func field(_ title: String, _ key: String) -> String {
    for part in title.split(separator: "|") where part.hasPrefix(key + "=") { return String(part.dropFirst(key.count + 1)) }
    return ""
}

/// Looks at the order of the windows every few milliseconds: was anything of a process above a cover,
/// and did a menu of it open?
final class Sampler: @unchecked Sendable {
    private let lock = NSLock()
    private var running = false, above = 0.0, longest = 0.0, menus = 0
    func start(target: Int32, cover: UInt32) {
        lock.withLock { running = true; above = 0; longest = 0; menus = 0 }
        Thread { [self] in
            var last = Notes.now()
            while lock.withLock({ running }) {
                let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[String: Any]] ?? []
                let now = Notes.now(), step = now - last
                last = now
                let coverAt = list.firstIndex { ($0[kCGWindowNumber as String] as? UInt32) == cover } ?? .max
                let own = list.enumerated().filter { ($0.element[kCGWindowOwnerPID as String] as? Int32) == target }
                let isAbove = own.contains { ($0.element[kCGWindowLayer as String] as? Int ?? 0) >= 0 && $0.offset < coverAt }
                let menu = own.contains { ($0.element[kCGWindowLayer as String] as? Int) == 101 }
                lock.withLock {
                    longest = max(longest, step)
                    if isAbove { above += step }
                    if menu { menus += 1 }
                }
                usleep(3_000)
            }
        }.start()
    }

    func stop() -> (ms: Int, step: Int, menu: Bool) {
        lock.withLock { running = false; return (Int((above * 1000).rounded()), Int((longest * 1000).rounded()), menus > 0) }
    }
}

/// The real system, but the tool's own windows are found by the names the tool gives them: they are
/// no applications that could be found by name.
final class ProbeSystem: InsideSystem, @unchecked Sendable {
    let real: SystemInside
    let lock = NSLock()
    var own: [String: Int32] = [:]
    init(real: SystemInside) { self.real = real }

    func find(_ name: String) async throws -> FoundApp {
        if let pid = lock.withLock({ own[name] }) {
            return FoundApp(name: name, bundleID: "probe." + name, url: URL(fileURLWithPath: CommandLine.arguments[0]), pid: pid)
        }
        return try await real.find(name)
    }

    func isOffLimits(pid: Int32?, bundleID: String) -> Bool { real.isOffLimits(pid: pid, bundleID: bundleID) }
    var frontmostPID: Int32? { real.frontmostPID }
    func isRunning(_ pid: Int32) -> Bool { real.isRunning(pid) }
    func launch(_ app: FoundApp) async throws -> Int32 { try await real.launch(app) }
    func activate(_ pid: Int32) { real.activate(pid) }
    var userHasJustChosen: Bool { real.userHasJustChosen }
    /// The stand-in types the usual way, and that is not the owner at the Mac: for the tool the user
    /// has been away as long as the mouse has.
    var userIdle: TimeInterval { ProcessInfo.processInfo.environment["FSP_USER_BUSY"] != nil ? 0 : mouseIdle() }
    func windows(of pid: Int32) -> [AppWindow] { real.windows(of: pid) }
    func keyWindow(of pid: Int32) -> UInt32? { real.keyWindow(of: pid) }
    func openNewWindow(in pid: Int32) -> Bool { real.openNewWindow(in: pid) }
    func bounds(of window: UInt32) -> Rect? { real.bounds(of: window) }
    func title(of window: UInt32, pid: Int32) -> String { real.title(of: window, pid: pid) }
    func window(of pid: Int32, at point: Point) -> UInt32? { real.window(of: pid, at: point) }
    func prepare(pid: Int32, window: UInt32) { real.prepare(pid: pid, window: window) }
    func letGo(pid: Int32, window: UInt32) { real.letGo(pid: pid, window: window) }
    func mouse(_ kind: InsideMouse, pid: Int32, window: UInt32, at point: Point, local: Point, clickState: Int, phase: Int) -> Bool {
        real.mouse(kind, pid: pid, window: window, at: point, local: local, clickState: clickState, phase: phase)
    }
    func scroll(dx: Double, dy: Double, pid: Int32, window: UInt32, at point: Point, local: Point) -> Bool {
        real.scroll(dx: dx, dy: dy, pid: pid, window: window, at: point, local: local)
    }
    func key(keyCode: UInt16, down: Bool, isModifier: Bool, modifiers: UInt64, pid: Int32) -> Bool {
        real.key(keyCode: keyCode, down: down, isModifier: isModifier, modifiers: modifiers, pid: pid)
    }
    func text(_ text: String, pid: Int32) -> Bool { real.text(text, pid: pid) }
    func role(at point: Point, pid: Int32) -> String? { real.role(at: point, pid: pid) }
    func focus(at point: Point, pid: Int32) -> Bool { real.focus(at: point, pid: pid) }
    var now: TimeInterval { real.now }
    func pause(_ seconds: TimeInterval) async { await real.pause(seconds) }
    func wait(_ seconds: TimeInterval) { real.wait(seconds) }
}

/// Plays the core: asks the host what the core would ask, in the order it would.
final class Probe: @unchecked Sendable {
    let place = AgentPlace()
    let frames = Frames()
    let dispatcher: HostDispatcher
    let controller: InsideController
    let observer: InsideObserver
    let system: ProbeSystem
    let frontmost: FrontmostTracker
    let layout = SystemKeyboardLayoutProvider()
    let monitor: SystemTakeoverMonitor
    let sampler = Sampler()
    var core: NativeCore?
    var user: Process?
    var hosts: [String: Process] = [:]
    var userPID: Int32 = 0, previousFront: Int32 = 0
    var passed = 0, failed: [String] = []
    let began = Notes.now()
    var commands = 0

    /// `withPage`: Chrome starts with the test page. A model finds its own way there.
    @MainActor
    init(withPage: Bool) {
        layout.startObserving()
        let targets = AgentTargetStore()
        let frontmost = FrontmostTracker()
        self.frontmost = frontmost
        let ignored = IgnoredWindowRegistry()
        let launcher = SystemAppLauncher(targets: targets)
        // A browser profile that is nobody's, so that nothing of the owner's is opened or changed.
        let chrome = ["--user-data-dir=" + directory + "/chrome", "--no-first-run", "--no-default-browser-check", "--disable-sync"]
            + (withPage ? ["file://" + directory + "/page.html"] : [])
            // A task may find a page open, as in a browser that somebody uses, and the tabs may be listed in the end.
            + (ProcessInfo.processInfo.environment["FSP_CHROME_ARGS"]?.split(separator: " ").map(String.init) ?? [])
        guard let hands = MacAgentInputSystem(frontmost: frontmost, ignoredWindows: ignored),
              let real = SystemInside(launcher: launcher, frontmost: frontmost, launchArguments: ["com.google.Chrome": chrome]) else {
            print("This macOS does not offer what working inside an application needs.")
            exit(1)
        }
        let system = ProbeSystem(real: real)
        self.system = system
        let place = self.place
        let capture = ScreenCaptureManager(
            backend: PlaceCaptureBackend(whole: SystemScreenCaptureBackend(), window: SystemWindowCapture(), place: place) { system.bounds(of: $0) }
        )
        controller = InsideController(
            system: system, place: place, targets: targets, letGo: { hands.letGo(of: $0) },
            onChange: { Task { await capture.handleDisplaysChanged() } }
        )
        observer = InsideObserver(controller: controller)
        observer.start()
        let controls = SystemAccessibilityBackend(ignoredWindowRegistry: ignored, targets: targets, frontmost: frontmost)
        dispatcher = HostDispatcher(
            capture: capture,
            input: InputController(
                backend: PlaceInputBackend(
                    whole: AgentInputBackend(system: hands, targets: targets),
                    inside: InsideInputBackend(system: system, place: place), place: place
                ),
                layout: layout
            ),
            accessibility: PlaceAccessibilityBackend(whole: controls, place: place, system: system) { await controls.element(at: $0, in: $1) },
            audio: NoAudio(),
            permissions: PermissionCoordinator(backend: SystemPermissionBackend()),
            secrets: InMemorySecretStore(),
            appLauncher: launcher,
            inside: controller,
            place: place
        )
        let frames = self.frames
        dispatcher.setStreamSinks(onFrame: { frames.take($0) }, onAudio: { _ in })
        let hotKeys = HotKeyController(backend: CarbonHotKeyBackend(), layout: layout)
        monitor = SystemTakeoverMonitor(
            surroundings: SystemTakeoverSurroundings(targets: targets, frontmost: frontmost, ignoredWindows: ignored, hotKeys: hotKeys)
        )
    }

    // MARK: Asking as the core does

    private struct Reply<T: Decodable>: Decodable {
        let ok: T?
        let error: PlatformError?
    }

    func ask<T: Decodable>(_ request: HostRequest, _ type: T.Type) async throws -> T? {
        let reply = try FreeSkyJSON.decode(Reply<T>.self, from: await dispatcher.handleRequest(request).json)
        if let error = reply.error { throw Failure(description: "\(error)") }
        return reply.ok
    }

    func send(_ request: HostRequest) async throws { _ = try await ask(request, HostNull.self) }
    func send(quietly request: HostRequest) async { _ = try? await send(request) }
    func pause(_ seconds: Double) async { try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000)) }
    func input(_ event: InputEvent) -> InputDispatchStatus { dispatcher.performInput(event) }

    func until(_ limit: Double, _ done: () async -> Bool) async -> Bool {
        let end = Notes.now() + limit
        while Notes.now() < end {
            if await done() { return true }
            await pause(0.05)
        }
        return await done()
    }

    /// The core takes a picture, judges the place, and only then presses.
    func look() async -> DisplayInfo? {
        ((try? await ask(.displays, [DisplayInfo].self)) ?? nil)?.first
    }

    func click(_ point: Point) async -> InputDispatchStatus {
        _ = try? await ask(.windowAt(at: point), WindowInfo.self)
        _ = try? await ask(.elementAt(at: point), Element.self)
        _ = input(.pointerMove(to: point))
        let down = input(.button(button: .left, down: true, at: point, clickCount: 1))
        guard down == .ok else { return down }
        await pause(0.05)
        return input(.button(button: .left, down: false, at: point, clickCount: 1))
    }

    func type(_ text: String) async -> Bool {
        _ = try? await ask(.activeWindow, WindowInfo.self)
        _ = try? await ask(.focusedElement, Element.self)
        var fine = true
        for character in text {
            fine = input(.text(grapheme: String(character))) == .ok && fine
            await pause(0.012)
        }
        return fine
    }

    func press(_ keys: [String]) async -> Bool {
        var fine = true
        for key in keys { fine = input(.key(key: key, down: true)) == .ok && fine }
        for key in keys.reversed() { fine = input(.key(key: key, down: false)) == .ok && fine }
        return fine
    }

    func elements() async -> [Element] { ((try? await ask(.elements(limit: 200), [Element].self)) ?? nil) ?? [] }

    func element(_ role: String, named name: String? = nil, below: Double = -.infinity) async -> Element? {
        await elements().first { $0.role.contains(role) && (name == nil || $0.name == name) && ($0.bounds?.y ?? -.infinity) > below }
    }

    // MARK: Keeping count

    func check(_ name: String, _ fine: Bool, _ detail: String = "") {
        if fine { passed += 1 } else { failed.append(name) }
        print("\(fine ? "ok  " : "FAIL") \(name)\(detail.isEmpty ? "" : "  [\(detail)]")")
        fflush(stdout)
    }

    func note(_ text: String) {
        print("     \(text)")
        fflush(stdout)
    }

    func tell(_ command: String) { Notes.append("user-command", command) }
    func tell(host kind: String, _ command: String) { Notes.append("host-\(kind)-command", command) }

    var userState: (active: Bool, key: Bool, f19: Int, foreign: Int, sent: Int, arrived: Int, held: Int, window: UInt32) {
        let parts = Notes.read("user-state").split(separator: " ")
        guard parts.count == 8 else { return (false, false, 0, 0, 0, 0, 0, 0) }
        let number = { (index: Int) in Int(parts[index]) ?? 0 }
        return (parts[0] == "true", parts[1] == "true", number(2), number(3), number(4), number(5), number(6), UInt32(number(7)))
    }

    var userIsInFront: Bool {
        let state = userState
        return frontmost.frontmostPID == userPID && state.active && state.key
    }

    var eventLines: Int { Notes.read("user-events").split(separator: "\n").count }

    /// How long the stand-in was without the keyboard since a line of its log, in ms.
    func lost(since line: Int) -> Int {
        var total = 0.0, begun: Double?
        for entry in Notes.read("user-events").split(separator: "\n").dropFirst(line) {
            let parts = entry.split(separator: " ")
            guard parts.count == 2, let at = Double(parts[1]) else { continue }
            if parts[0] == "resign", begun == nil { begun = at } else if parts[0] == "become", let start = begun { total += at - start; begun = nil }
        }
        return begun != nil ? -1 : Int((total * 1000).rounded())
    }

    var stopped = false
    func ownerIsBack() -> Bool {
        if !stopped, mouseIdle() < Notes.now() - began || userState.foreign > 0 {
            stopped = true
            print("STOPPED: the owner is back")
        }
        return stopped
    }

    func hostState(_ kind: String) -> String { String(Notes.read("host-\(kind)-state").split(separator: "\n").first ?? "") }
    func shield(_ kind: String) -> UInt32 { UInt32(Notes.read("host-\(kind)-state").split(separator: "\n").last ?? "") ?? 0 }

    // MARK: Beginning and ending

    func listen() {
        try? monitor.start(
            onActivity: { [weak self] in self?.core?.reportHumanActivity($0) },
            onEmergencyStop: { [weak self] in self?.core?.emergencyStop() }
        )
    }

    func run(_ arguments: [String]) -> Process {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        process.arguments = arguments
        try? process.run()
        return process
    }

    /// Starts the stand-in for the user and waits until it is in front. False if the owner is there.
    func begin() async -> Bool {
        let session = CGSessionCopyCurrentDictionary() as? [String: Any] ?? [:]
        let keyIdle = CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .keyDown)
        guard session["CGSSessionScreenIsLocked"] == nil, min(mouseIdle(), keyIdle) >= 60 else {
            print("The owner is at the Mac, or it is locked. Not started.")
            return false
        }
        try? FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
        Notes.write("page.html", page)
        previousFront = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
        for file in ["user-state", "user-command", "user-events", "host-native-state", "host-native-command", "host-webkit-state", "host-webkit-command"] {
            try? FileManager.default.removeItem(atPath: directory + "/" + file)
        }
        let user = run(["user", directory])
        self.user = user
        userPID = user.processIdentifier
        _ = await until(4) { self.userIsInFront }
        listen()
        guard userIsInFront else {
            print("The stand-in for the user did not come forward. Not started.")
            return false
        }
        return true
    }

    func end(apps: [Int32] = []) async {
        await send(quietly: .stopCapture)
        await send(quietly: .leaveApp)
        for pid in apps { NSRunningApplication(processIdentifier: pid)?.terminate() }
        tell("quit \(previousFront)")
        await pause(1.2)
        if user?.isRunning == true { user?.terminate() }
        for host in hosts.values where host.isRunning { host.terminate() }
        monitor.stop()
        // Time to quit by itself, so that none of its helpers is left behind.
        _ = await until(5) { apps.allSatisfy { NSRunningApplication(processIdentifier: $0)?.isTerminated ?? true } }
        await pause(0.8)
        for pid in apps { if let app = NSRunningApplication(processIdentifier: pid), !app.isTerminated { app.forceTerminate() } }
        print("\n\(passed) passed, \(failed.count) failed\(failed.isEmpty ? "" : ": " + failed.joined(separator: "; "))")
        print("front now \(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0), before \(previousFront). Owner came back: \(stopped)")
    }

    // MARK: Live

    struct Target {
        let name: String
        /// The tool's own host of that kind, `nil` for Chrome.
        let kind: String?
        let pid: Int32
        var state: () -> String
    }

    func cover(_ bounds: Rect) async -> Bool {
        tell("cover \(Int(bounds.x) - 10) \(Int(bounds.y) - 10) \(Int(bounds.w) + 20) \(Int(bounds.h) + 20)")
        return await until(1.5) {
            guard self.userIsInFront, let user = listed().first(where: { $0.id == self.userState.window }) else { return false }
            return user.bounds.contains(CGRect(x: bounds.x, y: bounds.y, width: bounds.w, height: bounds.h))
        }
    }

    func live() async {
        guard await begin() else { return await end() }
        guard NSRunningApplication.runningApplications(withBundleIdentifier: "com.google.Chrome").isEmpty else {
            print("The owner has Chrome running. Not started.")
            return await end()
        }
        for kind in ["native", "webkit"] {
            let host = run(["host", directory, kind])
            hosts[kind] = host
            system.lock.withLock { system.own["probe-" + kind] = host.processIdentifier }
        }
        _ = await until(4) { !self.hostState("native").isEmpty && self.hostState("webkit").contains("fps=") }
        var apps: [Int32] = []
        for name in ["probe-native", "probe-webkit", "Google Chrome"] where !ownerIsBack() {
            await one(name, &apps)
        }
        if !ownerIsBack() { await closedMeanwhile() }
        await end(apps: apps)
    }

    func one(_ name: String, _ apps: inout [Int32]) async {
        let kind = name.hasPrefix("probe-") ? String(name.dropFirst(6)) : nil
        let label = kind ?? "chrome"
        // Going inside.
        let line = eventLines
        var start = Notes.now()
        let info: WindowInfo
        do {
            guard let got = try await ask(.workInside(app: name), WindowInfo.self) else { return check("\(label): work inside", false, "no answer") }
            info = got
        } catch {
            return check("\(label): work inside", false, "\(error)")
        }
        guard let inside = place.inside, let bounds = info.bounds else { return check("\(label): work inside", false, "no window") }
        if kind == nil { apps.append(inside.pid) }
        check("\(label): work inside", true, "\(Int((Notes.now() - start) * 1000)) ms, \(Int(bounds.w))x\(Int(bounds.h)), user without keyboard \(lost(since: line)) ms")
        let target = Target(name: label, kind: kind, pid: inside.pid) { [self] in
            if let kind { return hostState(kind) }
            return system.real.title(of: place.inside?.windowID ?? 0, pid: inside.pid)
        }
        if kind == nil { _ = await until(6) { target.state().contains("fps=") } }
        let seen = await look()
        check("\(label): the one display is its window", seen?.id == AgentPlace.displayID && seen?.bounds == system.bounds(of: inside.windowID), "\(seen.map { "\($0.bounds)" } ?? "-")")
        let coveredNow = await cover(bounds)
        frames.forget()
        do {
            try await send(.startCapture(options: CaptureOptions(maxFps: 10, excludedApps: [])))
        } catch {
            check("\(label): its picture", false, "\(error)")
        }
        _ = await until(4) { self.frames.count > 0 }
        if let frame = frames.last, let seen {
            check("\(label): its picture is of the window, while the user's window lies over it",
                  coveredNow && Double(frame.width) == (seen.bounds.w * seen.scale).rounded() && Double(frame.height) == (seen.bounds.h * seen.scale).rounded() && frame.cursor == nil,
                  "\(frame.width)x\(frame.height), covered \(coveredNow)")
        } else {
            check("\(label): its picture is of the window, while the user's window lies over it", false, "no picture")
        }
        tell("type on")
        let typedBefore = userState
        let count = { Int(field(target.state(), "b")) ?? -1 }
        let top = (await element("button", named: "FSPButton"))?.bounds?.y ?? -.infinity
        let cover = userState.window

        /// One action under the user's key window: what arrived, what showed, what the user lost.
        func act(_ what: String, cycles: Int = 3, _ action: (Int) async -> (fine: Bool, detail: String)) async {
            var fine = 0, above = 0, menus = 0, away = 0, details: [String] = []
            for cycle in 1...cycles where !ownerIsBack() {
                _ = await self.cover(system.bounds(of: place.inside?.windowID ?? 0) ?? bounds)
                let line = eventLines
                sampler.start(target: inside.pid, cover: cover)
                await pause(0.05)
                let result = await action(cycle)
                await pause(0.7)
                let sampled = sampler.stop()
                if result.fine { fine += 1 } else { details.append("\(cycle): \(result.detail)") }
                above += sampled.ms
                if sampled.menu { menus += 1 }
                away += max(0, lost(since: line))
            }
            check("\(label): \(what)", fine == cycles && above == 0 && menus == 0 && away == 0 && userIsInFront,
                  "arrived \(fine)/\(cycles), above the user's window \(above) ms, menus opened \(menus), user without keyboard \(away) ms, user front and key \(userIsInFront)\(details.isEmpty ? "" : ", " + details.joined(separator: "; "))")
        }

        await act("a click") { _ in
            guard let button = await self.element("button", named: "FSPButton")?.bounds else { return (false, "no button") }
            let before = count()
            let status = await self.click(button.center)
            let arrived = await self.until(1.5) { count() == before + 1 }
            return (arrived, "status \(status), b \(before)->\(count())")
        }
        if let button = await element("button", named: "FSPButton")?.bounds {
            sampler.start(target: inside.pid, cover: cover)
            let right = input(.button(button: .right, down: true, at: button.center, clickCount: 1))
            let beside = input(.button(button: .left, down: true, at: Point(x: bounds.x - 40, y: bounds.y - 40), clickCount: 1))
            await pause(0.4)
            let seen = sampler.stop()
            check("\(label): a right click and a click beside the window say that this cannot be done from inside",
                  right == .notFromInside && beside == .notFromInside && !seen.menu && userIsInFront, "\(right), \(beside), menu \(seen.menu)")
        }
        await act("typing 20 letters") { _ in
            guard let place = await self.element("text_field", below: top)?.bounds else { return (false, "no field") }
            let before = Int(field(target.state(), "n")) ?? -1
            _ = await self.click(place.center)
            await self.pause(0.2)
            let typed = await self.type(String(repeating: "a", count: 20))
            let right = await self.until(1.5) { (Int(field(target.state(), "n")) ?? -1) == before + 20 && field(target.state(), "a") == "1" }
            return (right, "typed \(typed), n \(before)->\(field(target.state(), "n"))")
        }
        // As the prompt asks: click the list, type the beginning of the entry, press enter, in one reply.
        await act("a list chosen from by typing") { cycle in
            // The core is told of a list as of a button. It lies below the button of the page.
            guard let button = await self.element("button", named: "FSPButton")?.bounds else { return (false, "no list") }
            let list = Rect(x: button.x, y: button.y + 87, w: button.w, h: button.h)
            let wanted = ["beta", "gamma", "alpha"][(cycle - 1) % 3]
            // A browser takes letters that follow each other within a second for one word.
            await self.pause(1.2)
            let status = await self.click(list.center)
            let typed = await self.type(String(wanted.prefix(2)))
            _ = await self.press(["enter"])
            let chosen = await self.until(1.5) { field(target.state(), "s") == wanted }
            return (chosen, "status \(status), typed \(typed), wanted \(wanted), is \(field(target.state(), "s"))")
        }
        // The window is moved between the picture and the click.
        await act("a click after the window was moved") { cycle in
            // The picture first, then what is in it, as the core does.
            guard await self.look() != nil, let button = await self.element("button", named: "FSPButton")?.bounds else { return (false, "no button") }
            let before = count()
            let (dx, dy) = cycle % 2 == 1 ? (60.0, 40.0) : (-60.0, -40.0)
            if let kind { self.tell(host: kind, "move \(dx) \(dy)") } else { self.moveByAccessibility(inside, dx, dy) }
            await self.pause(0.4)
            let moved = self.system.bounds(of: inside.windowID)
            let status = await self.click(button.center)
            let arrived = await self.until(1.5) { count() == before + 1 }
            return (arrived, "status \(status), b \(before)->\(count()), window now at \(moved.map { "\(Int($0.x)),\(Int($0.y))" } ?? "-")")
        }
        if kind != "native" {
            note("\(label): under the user's window: frames a second \(field(target.state(), "fps")), page \(field(target.state(), "vis"))")
        }
        if let kind {
            // The application comes forward by itself.
            var back = 0, longest = 0
            for _ in 1...3 where !ownerIsBack() {
                _ = await self.cover(system.bounds(of: inside.windowID) ?? bounds)
                let line = eventLines
                tell(host: kind, "activate")
                await pause(1.0)
                if userIsInFront { back += 1 }
                longest = max(longest, lost(since: line))
            }
            if longest == 0, back == 3 {
                note("\(label): macOS did not let it come forward by itself, so there was nothing to give back")
            } else {
                check("\(label): it comes forward by itself, and the user has the front place back", back == 3, "\(back)/3, without keyboard at most \(longest) ms")
            }
        }
        // A window of a third application lies over it, not one of the application in front.
        let other = kind == "native" ? "webkit" : "native"
        tell("cover 60 120 420 320")
        await pause(0.4)
        let now = system.bounds(of: inside.windowID) ?? bounds
        tell(host: other, "shield \(Int(now.x) - 10) \(Int(now.y) - 10) \(Int(now.w) + 20) \(Int(now.h) + 20)")
        _ = await until(1.5) { self.shield(other) != 0 && listed().contains { $0.id == self.shield(other) } }
        // Does a page that nobody can see stay awake while its window is in the agent's picture?
        await pause(3)
        let asleep = "frames a second \(field(target.state(), "fps")), page \(field(target.state(), "vis"))"
        var above = 0, arrived = 0
        for _ in 1...3 where !ownerIsBack() {
            tell(host: other, "shield \(Int(now.x) - 10) \(Int(now.y) - 10) \(Int(now.w) + 20) \(Int(now.h) + 20)")
            await pause(0.5)
            guard let button = await element("button", named: "FSPButton")?.bounds else { continue }
            let before = count()
            sampler.start(target: inside.pid, cover: shield(other))
            _ = await click(button.center)
            if await until(1.2, { count() == before + 1 }) { arrived += 1 }
            await pause(0.4)
            above += sampler.stop().ms
        }
        tell(host: other, "unshield")
        if kind != "native" { note("\(label): after 3 s under a window of a third application: \(asleep)") }
        note("\(label): under a window of a third application: arrived \(arrived)/3, above that window \(above) ms in all, user front and key \(userIsInFront)")
        start = Notes.now()
        tell("type off")
        await pause(0.4)
        let typedAfter = userState
        check("\(label): the user lost no letter",
              typedAfter.arrived - typedBefore.arrived == typedAfter.sent - typedBefore.sent,
              "sent \(typedAfter.sent - typedBefore.sent), arrived \(typedAfter.arrived - typedBefore.arrived), held back \(typedAfter.held - typedBefore.held)")
        await send(quietly: .stopCapture)
        await send(quietly: .leaveApp)
        let after = await look()
        check("\(label): back on the whole screen", !place.isInside && after?.id != AgentPlace.displayID)
    }

    func moveByAccessibility(_ inside: InsideWindow, _ dx: Double, _ dy: Double) {
        let app = AXUIElementCreateApplication(inside.pid)
        var value: CFTypeRef?
        guard AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute as CFString, &value) == .success, let value,
              let bounds = system.bounds(of: inside.windowID) else { return }
        var place = CGPoint(x: bounds.x + dx, y: bounds.y + dy)
        if let position = AXValueCreate(.cgPoint, &place) {
            AXUIElementSetAttributeValue(value as! AXUIElement, kAXPositionAttribute as CFString, position)
        }
    }

    /// The window the agent works in is closed under its hands.
    func closedMeanwhile() async {
        guard (try? await ask(.workInside(app: "probe-native"), WindowInfo.self)) != nil, let seen = await look() else {
            return check("closed meanwhile: work inside", false)
        }
        tell(host: "native", "close")
        await pause(0.6)
        let status = input(.button(button: .left, down: true, at: seen.bounds.center, clickCount: 1))
        var lost = false
        do { _ = try await ask(.displays, [DisplayInfo].self) } catch { lost = "\(error)".contains("sessionLost") }
        check("a window that is closed meanwhile: the click says that it is not there, and the picture that it is gone", status == .notThere && lost, "status \(status), picture lost \(lost)")
        await send(quietly: .leaveApp)
    }

    /// Goes inside one application and sends it Command+N, to see what it says about its windows.
    func keys(_ name: String) async {
        guard NSWorkspace.shared.runningApplications.allSatisfy({ $0.localizedName != name }) else { return print("\(name) is running. Not started.") }
        guard await begin() else { return await end() }
        var pid: Int32 = 0
        do {
            let info = try await ask(.workInside(app: name), WindowInfo.self)
            pid = place.inside?.pid ?? 0
            print("inside: \(info?.title ?? "-"), window \(place.inside?.windowID ?? 0), key \(system.keyWindow(of: pid).map(String.init) ?? "none"), windows \(system.windows(of: pid).map(\.id))")
            _ = await look()
            // As a model does that finds the panel in which a document is chosen.
            if let button = await element("button", named: "New Document")?.bounds {
                let status = await click(button.center)
                await pause(3)
                let seen = await look()
                print("clicked New Document: \(status). Now window \(place.inside?.windowID ?? 0), key \(system.keyWindow(of: pid).map(String.init) ?? "none"), windows \(system.windows(of: pid).map(\.id)), display \(seen.map { "\($0.bounds)" } ?? "-")")
            }
            let pressed = [input(.key(key: "mod", down: true)), input(.key(key: "n", down: true)), input(.key(key: "n", down: false)), input(.key(key: "mod", down: false))]
            await pause(1.5)
            print("mod+n sent: \(pressed). Now window \(place.inside?.windowID ?? 0), key \(system.keyWindow(of: pid).map(String.init) ?? "none"), windows \(system.windows(of: pid).map(\.id)), user front and key \(userIsInFront)")
        } catch {
            print("failed: \(error)")
        }
        await end(apps: pid == 0 ? [] : [pid])
    }

    // MARK: A task for the real agent

    func say(_ began: Double, _ event: [String: Any]) {
        let line: [String: Any] = ["ms": Int((Notes.now() - began) * 1000), "event": event]
        if let data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys, .withoutEscapingSlashes]),
           let text = String(data: data, encoding: .utf8) {
            print(text)
            fflush(stdout)
        }
    }

    /// The applications a task may start. They are the test's only if they did not run before.
    static let testApps = ["com.apple.TextEdit", "com.apple.calculator", "com.google.Chrome"]

    func task(_ text: String, alone: Bool, aside: Bool, limit: Double) async {
        #if FREESKY_LINK_CORE
        let owners = Self.testApps.filter { !NSRunningApplication.runningApplications(withBundleIdentifier: $0).isEmpty }
        guard owners.isEmpty else { return print("The owner has \(owners.joined(separator: ", ")) running. Not started.") }
        if alone {
            previousFront = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
            let keyIdle = CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .keyDown)
            guard min(mouseIdle(), keyIdle) >= 60 else { return print("The owner is at the Mac. Not started.") }
            listen()
        } else {
            guard await begin() else { return await end() }
        }
        guard let core = try? NativeCore(configDir: directory, host: dispatcher) else {
            print("The core did not start.")
            return alone ? () : await end()
        }
        self.core = core
        let frames = self.frames
        dispatcher.setStreamSinks(onFrame: { core.pushFrame($0); frames.take($0) }, onAudio: { _ in })
        let began = Notes.now()
        let line = eventLines
        let typed = userState
        if !alone, !aside {
            // Over everything, and typing all the time.
            let screen = CGDisplayBounds(CGMainDisplayID())
            tell("cover 0 30 \(Int(screen.width)) \(Int(screen.height) - 30)")
            await pause(0.4)
            tell("type on")
        }
        var steps = 0, inside = "", finished = false, worked = false, answer = ""
        var sampled: Int32 = 0, above = 0, places: [String] = []
        var first: (id: UInt32, bounds: Rect?)?
        let watchdog = Task {
            try? await Task.sleep(nanoseconds: UInt64(limit * 1_000_000_000))
            guard !Task.isCancelled else { return }
            self.say(began, ["limit": "time ran out"])
            _ = core.send(.stop)
            try? await Task.sleep(nanoseconds: 2_000_000_000)
            core.shutdown()
        }
        _ = core.send(.activate)
        _ = core.send(.instruct(text: text))
        loop: for await event in core.events {
            switch event {
            case .state(let state):
                say(began, ["state": state.rawValue])
                if state == .executing { worked = true }
                // Refused, or waiting for an answer that nobody gives.
                if worked, state == .listening, !finished {
                    try? await Task.sleep(nanoseconds: 400_000_000)
                    break loop
                }
            case .actionStarted(_, let action, let summary):
                steps += 1
                var described = (try? JSONSerialization.jsonObject(with: FreeSkyJSON.encode(action))) as? [String: Any] ?? [:]
                // What is typed is nobody's business here.
                if let typedText = described["text"] as? String { described["text"] = nil; described["characters"] = typedText.count }
                say(began, ["action": described, "summary": summary])
            case .actionFinished(_, let outcome):
                say(began, ["outcome": (try? JSONSerialization.jsonObject(with: FreeSkyJSON.encode(outcome))) ?? "?"])
            case .message(_, .agent, let text, true):
                say(began, ["says": text])
            case .confirmationNeeded(let id, let message, let risk):
                say(began, ["asks": message, "risk": risk.rawValue])
                _ = core.send(.answer(id: id, approve: true))
            case .inside(let app, let waiting):
                if let app { inside = app }
                places.append(app ?? "whole screen")
                // Was anything of that application above the user's window while the agent was in it?
                if sampled != 0 { above += sampler.stop().ms; sampled = 0 }
                if first == nil, let window = place.inside?.windowID { first = (window, system.bounds(of: window)) }
                if app != nil, !alone, let pid = place.inside?.pid {
                    sampled = pid
                    sampler.start(target: pid, cover: userState.window)
                }
                say(began, ["inside": app ?? "", "waiting": waiting])
            case .question(let text):
                say(began, ["question": text])
            case .problem(let message, let hint):
                say(began, ["problem": message, "hint": hint ?? ""])
            case .capabilities(let capabilities):
                say(began, ["inside_apps_possible": capabilities.insideApps])
            case .taskFinished(let summary, let note, let reply, _):
                finished = true
                answer = reply ?? note ?? ""
                say(began, ["finished": summary, "note": note ?? "", "answer": reply ?? ""])
                break loop
            default:
                break
            }
        }
        watchdog.cancel()
        let seconds = Notes.now() - began
        if sampled != 0 { above += sampler.stop().ms }
        if !alone { tell("type off") }
        // The core leaves the application by itself when the task is over.
        await pause(1.5)
        let left = !place.isInside
        let stayed = first.map { "\($0.bounds.map { "\(Int($0.x)),\(Int($0.y)) \(Int($0.w))x\(Int($0.h))" } ?? "-") -> \(system.bounds(of: $0.id).map { "\(Int($0.x)),\(Int($0.y)) \(Int($0.w))x\(Int($0.h))" } ?? "gone")" } ?? ""
        let now = userState
        // What the test's own windows are called in the end, and who is in front.
        let started = Self.testApps.flatMap { NSRunningApplication.runningApplications(withBundleIdentifier: $0) }
        let titles = started.flatMap { app in
            system.real.windows(of: app.processIdentifier).map { system.real.title(of: $0.id, pid: app.processIdentifier) }
        }
        let front = NSWorkspace.shared.frontmostApplication?.localizedName ?? ""
        var tabs: [String] = []
        if let address = ProcessInfo.processInfo.environment["FSP_TABS"].flatMap(URL.init(string:)),
           let (data, _) = try? await URLSession.shared.data(from: address),
           let list = try? JSONSerialization.jsonObject(with: data) as? [[String: Any]] {
            tabs = list.filter { $0["type"] as? String == "page" }.map { "\($0["url"] as? String ?? "") = \($0["title"] as? String ?? "")" }
        }
        _ = core.send(.deactivate)
        await pause(0.5)
        say(began, ["summary": [
            "inside": inside, "places": places, "finished": finished, "seconds": Int(seconds), "steps": steps, "answer": answer,
            "above_the_user_ms_while_inside": above, "left_by_itself": left, "first_window_before_and_after": stayed, "titles": titles, "tabs": tabs, "front_at_the_end": front,
            "letters_sent": now.sent - typed.sent, "letters_arrived": now.arrived - typed.arrived,
            "letters_held_back": now.held - typed.held, "user_without_keyboard_ms": lost(since: line),
        ] as [String: Any]])
        core.shutdown()
        let pids = started.map(\.processIdentifier)
        if !alone { await end(apps: pids) } else {
            monitor.stop()
            started.forEach { $0.terminate() }
        }
        #else
        print("Built without the core.")
        #endif
    }
}

let application = NSApplication.shared
switch arguments[1] {
case "user":
    application.setActivationPolicy(.regular)
    let user = MainActor.assumeIsolated { User() }
    application.delegate = user
    application.run()
case "host":
    application.setActivationPolicy(.regular)
    let host = MainActor.assumeIsolated { Host(kind: arguments.count > 3 ? arguments[3] : "native") }
    application.delegate = host
    application.run()
default:
    application.setActivationPolicy(.accessory)
    var rest = Array(arguments.dropFirst(3))
    let mode = arguments[1]
    var alone = false, aside = false, limit = 150.0
    while let first = rest.first, first.hasPrefix("--") {
        rest.removeFirst()
        if first == "--alone" { alone = true }
        if first == "--aside" { aside = true }
        if first == "--limit", let seconds = rest.first.flatMap(Double.init) { limit = seconds; rest.removeFirst() }
    }
    let text = rest.joined(separator: " ")
    let probe = MainActor.assumeIsolated { Probe(withPage: mode != "task") }
    Task.detached {
        if mode == "task" { await probe.task(text, alone: alone, aside: aside, limit: limit) }
        else if mode == "keys" { await probe.keys(text) }
        else { await probe.live() }
        exit(0)
    }
    // Whatever happens, it does not stay.
    DispatchQueue.main.asyncAfter(deadline: .now() + (mode == "task" ? limit + 40 : 280)) { exit(3) }
    application.run()
}
