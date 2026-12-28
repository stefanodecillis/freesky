// Tries the agent's own desktop on a real Mac, through the same `HostDispatcher` that FreeSky uses,
// with the requests and input events the core would send. Not part of the application.
//
//   swift run FreeSkyDesktopProbe run <directory> <round>     the requests of the core, by hand
//   swift run FreeSkyDesktopProbe menu <directory>            what an open menu there does to the user's keys
//   swift run FreeSkyDesktopProbe task <config directory> [--alone] [--limit <seconds>] <task>
//
// `task` gives the real core one task with the model of `config.toml` in that directory, never FreeSky's
// own, and prints what happens as JSON lines, without typed text and without pictures. Somebody types
// into the stand-in all the while, unless `--alone`.
//
// It starts a small application that stands in for the user: in front, with a key window, counting
// the keys it gets. Everything is opened on the agent's desktop, used there, and closed again.
// Run it only on a Mac whose owner is away: it does not start while they are at it, and ends when
// they come back.

import AppKit
import ApplicationServices
import CoreGraphics
import FreeSkyKit
import ImageIO

let arguments = CommandLine.arguments
guard arguments.count >= 3, ["run", "menu", "task", "user"].contains(arguments[1]) else {
    print("""
    usage: FreeSkyDesktopProbe run <directory> <round>
           FreeSkyDesktopProbe menu <directory>
           FreeSkyDesktopProbe task <config directory> [--alone] [--limit <seconds>] <task>
    """)
    exit(2)
}
let directory = arguments[2]
let mark: Int64 = 0x4653_5052_4F42_4534

/// Outside of the main actor, so that timers may use them.
enum Notes {
    static func timestamp() -> Double { CFAbsoluteTimeGetCurrent().truncatingRemainder(dividingBy: 100_000) }

    static func append(_ file: String, to directory: String, _ line: String) {
        let path = directory + "/" + file
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        guard let handle = FileHandle(forWritingAtPath: path) else { return }
        handle.seekToEndOfFile()
        handle.write(Data((line + "\n").utf8))
        handle.closeFile()
    }
}

/// The stand-in for the user.
@MainActor
final class User: NSObject, NSApplicationDelegate {
    /// The letter it types. Counted, and never let into the field.
    static let letter: UInt16 = 38
    var window: NSWindow!
    var f19 = 0, foreign = 0, sent = 0, arrived = 0, presses = 0, held = 0, last = ""
    var typing = false
    var burst = 0

    /// A key the usual way, as from a keyboard.
    func type() {
        let source = CGEventSource(stateID: .hidSystemState)
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: source, virtualKey: Self.letter, keyDown: down) else { return }
            event.flags = []
            event.setIntegerValueField(.eventSourceUserData, value: mark)
            event.post(tap: .cghidEventTap)
        }
        sent += 1
    }

    /// A click on its own window, as from a mouse. The pointer goes back to where it was.
    func click() {
        guard let home = CGEvent(source: nil)?.location, let screen = NSScreen.screens.first else { return }
        let at = CGPoint(x: window.frame.midX, y: screen.frame.height - window.frame.minY - 20)
        let source = CGEventSource(stateID: .hidSystemState)
        for type in [CGEventType.leftMouseDown, .leftMouseUp] {
            let event = CGEvent(mouseEventSource: source, mouseType: type, mouseCursorPosition: at, mouseButton: .left)
            event?.setIntegerValueField(.eventSourceUserData, value: mark)
            event?.post(tap: .cghidEventTap)
            usleep(30_000)
        }
        CGWarpMouseCursorPosition(home)
        CGAssociateMouseAndMouseCursorPosition(1)
    }

    func applicationDidFinishLaunching(_ note: Notification) {
        let top = NSScreen.screens[0].frame.height
        window = NSWindow(
            contentRect: NSRect(x: 120, y: top - 520, width: 420, height: 160), styleMask: [.titled],
            backing: .buffered, defer: false
        )
        window.title = "FreeSky probe: stands in for you (closes by itself)"
        let field = NSTextField(frame: NSRect(x: 10, y: 60, width: 300, height: 24))
        window.contentView?.addSubview(field)
        NSApp.activate(ignoringOtherApps: true)
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(field)
        NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .leftMouseDown]) { [self] event in
            if event.type == .leftMouseDown {
                presses += 1
                return event
            }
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
                    Notes.append("user-events.log", to: directory, (isNow ? "become " : "resign ") + String(format: "%.3f", Notes.timestamp()))
                }
            }
        }
        // Somebody who types: five letters a second.
        Timer.scheduledTimer(withTimeInterval: 0.2, repeats: true) { [self] _ in
            MainActor.assumeIsolated {
                if burst > 0 {
                    // Typed blind, whatever has the keyboard, as long as this application is in front.
                    burst -= 1
                    if NSWorkspace.shared.frontmostApplication?.processIdentifier == getpid() { type() }
                } else if typing {
                    // Only into its own window: a letter must never land elsewhere.
                    if NSApp.isActive, window.isKeyWindow { type() } else { held += 1 }
                }
            }
        }
        let began = CFAbsoluteTimeGetCurrent()
        Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { [self] _ in
            MainActor.assumeIsolated {
                try? "\(NSApp.isActive) \(window.isKeyWindow) \(f19) \(foreign) \(sent) \(arrived) \(presses) \(held)".write(
                    toFile: directory + "/user-state", atomically: true, encoding: .utf8
                )
                if CFAbsoluteTimeGetCurrent() - began > 400 { exit(0) }
                let command = (try? String(contentsOfFile: directory + "/user-command", encoding: .utf8)) ?? ""
                guard command != last else { return }
                last = command
                let words = command.split(separator: " ").dropFirst().map(String.init)
                switch words.first {
                case "type": typing = words.last == "on"
                case "burst": burst = Int(words.last ?? "") ?? 0
                case "click": click()
                case "quit":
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
    }
}

/// A page that says in its title what was done to it, so that nothing has to be read off a picture.
let page = #"""
<!doctype html><html><head><meta charset=utf-8><title>FSP|init</title>
<style>body{margin:0;font:14px sans-serif;background:#fff}
#b,#t,#s,#a{position:absolute;left:20px}
#b{top:15px;width:140px;height:36px}#t{top:65px;width:200px;height:26px}
#s{top:148px;width:140px;height:28px}#a{left:250px;top:15px;width:110px;height:110px}</style></head><body>
<button id=b>FSPButton</button><input id=t><select id=s><option>alpha<option>beta<option>gamma</select><div id=a></div>
<script>
let nb=0,fr=0,fps=0,last=performance.now();
b.onclick=()=>nb++;
function raf(){fr++;a.style.background='hsl('+(fr*7%360)+',80%,50%)';requestAnimationFrame(raf)}requestAnimationFrame(raf);
setInterval(()=>{const n=performance.now();fps=Math.round(fr*1000/(n-last));fr=0;last=n;
document.title='FSP|b='+nb+'|t='+t.value+'|s='+s.value+'|fps='+fps+'|';},300);
</script></body></html>
"""#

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
    var count: Int { lock.withLock { number } }
    var last: CapturedFrame? { lock.withLock { newest } }
}

struct Listed {
    let id: UInt32, pid: Int32, layer: Int
    let bounds: CGRect
}

func listed(_ option: CGWindowListOption = .optionOnScreenOnly) -> [Listed] {
    let entries = CGWindowListCopyWindowInfo(option, kCGNullWindowID) as? [[String: Any]] ?? []
    return entries.compactMap { entry in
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

/// Plays the core: asks the host what the core would ask, in the order it would.
final class Probe: @unchecked Sendable {
    let round: String
    let desktop = AgentDesktopState()
    let frames = Frames()
    let dispatcher: HostDispatcher
    let controller: OwnDesktopController
    let observer: OwnDesktopObserver
    let frontmost: FrontmostTracker
    let layout = SystemKeyboardLayoutProvider()
    var user: Process?
    var userPID: Int32 = 0
    var previousFront: Int32 = 0
    var passed = 0, failed: [String] = []
    let began = CFAbsoluteTimeGetCurrent()
    var watchesOwner = true
    let chromeProfile: String
    let monitor: SystemTakeoverMonitor
    var core: NativeCore?

    /// `withPage`: Chrome starts with the test page. A model finds its own way there.
    @MainActor
    init(round: String, withPage: Bool = true) {
        self.round = round
        chromeProfile = directory + "/chrome-\(round)"
        layout.startObserving()
        let targets = AgentTargetStore()
        let frontmost = FrontmostTracker()
        self.frontmost = frontmost
        let ignored = IgnoredWindowRegistry()
        guard let system = MacAgentInputSystem(frontmost: frontmost, ignoredWindows: ignored) else {
            print("This macOS does not give the agent a pointer of its own.")
            exit(1)
        }
        let launcher = SystemAppLauncher(targets: targets)
        let page = "file://" + directory + "/page.html"
        // A browser profile that is nobody's, so that nothing of the owner's is opened or changed.
        let chrome = ["--user-data-dir=" + chromeProfile, "--no-first-run", "--no-default-browser-check", "--disable-sync"]
            + (withPage ? [page] : [])
        controller = OwnDesktopController(
            system: SystemOwnDesktop(launcher: launcher, frontmost: frontmost, launchArguments: ["com.google.Chrome": chrome]),
            state: desktop, targets: targets, letGo: { system.letGo(of: $0) }
        )
        observer = OwnDesktopObserver(controller: controller, state: desktop)
        observer.start()

        dispatcher = HostDispatcher(
            capture: ScreenCaptureManager(backend: DesktopCaptureBackend(inner: SystemScreenCaptureBackend(), desktop: desktop)),
            input: InputController(backend: AgentInputBackend(system: system, targets: targets, desktop: desktop), layout: layout),
            accessibility: SystemAccessibilityBackend(
                ignoredWindowRegistry: ignored, targets: targets, frontmost: frontmost, desktop: desktop
            ),
            audio: NoAudio(),
            permissions: PermissionCoordinator(backend: SystemPermissionBackend()),
            secrets: InMemorySecretStore(),
            appLauncher: launcher,
            desktop: desktop,
            ownDesktop: controller
        )
        let frames = self.frames
        dispatcher.setStreamSinks(onFrame: { frames.take($0) }, onAudio: { _ in })
        // The same ear for the user that FreeSky has. FSP_NOGUARD leaves the menus alone, to see what
        // they do to the user without it.
        let controller = self.controller
        let guards = ProcessInfo.processInfo.environment["FSP_NOGUARD"] == nil
        let hotKeys = HotKeyController(backend: CarbonHotKeyBackend(), layout: layout)
        monitor = SystemTakeoverMonitor(
            surroundings: SystemTakeoverSurroundings(targets: targets, frontmost: frontmost, ignoredWindows: ignored, hotKeys: hotKeys),
            onKey: { if guards { controller.userActed() } }
        ) { _, scrolled in
            if guards, !scrolled { controller.userActed() }
        }
    }

    func listen() {
        try? monitor.start(
            onActivity: { [weak self] in self?.core?.reportHumanActivity($0) },
            onEmergencyStop: { [weak self] in self?.core?.emergencyStop() }
        )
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
        previousFront = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
        for file in ["user-state", "user-command", "user-events.log"] { try? FileManager.default.removeItem(atPath: directory + "/" + file) }
        let user = Process()
        user.executableURL = URL(fileURLWithPath: CommandLine.arguments[0])
        user.arguments = ["user", directory]
        try? user.run()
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

    func end() async {
        user("quit \(previousFront)")
        await pause(1.2)
        if user?.isRunning == true { user?.terminate() }
        monitor.stop()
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

    func send(_ request: HostRequest) async throws {
        _ = try await ask(request, HostNull.self)
    }

    func pause(_ seconds: Double) async {
        try? await Task.sleep(nanoseconds: UInt64(seconds * 1_000_000_000))
    }

    func input(_ event: InputEvent) -> Bool {
        dispatcher.performInput(event) == .ok
    }

    /// The core judges the place first, and only then presses.
    func click(_ point: Point) async -> Bool {
        _ = try? await ask(.windowAt(at: point), WindowInfo.self)
        _ = try? await ask(.elementAt(at: point), Element.self)
        guard input(.pointerMove(to: point)), input(.button(button: .left, down: true, at: point, clickCount: 1)) else {
            return false
        }
        await pause(0.05)
        let released = input(.button(button: .left, down: false, at: point, clickCount: 1))
        await pause(0.25)
        return released
    }

    func judgeKeyboard() async {
        _ = try? await ask(.activeWindow, WindowInfo.self)
        _ = try? await ask(.focusedElement, Element.self)
    }

    func press(_ keys: [String]) async -> Bool {
        await judgeKeyboard()
        var fine = true
        for key in keys { fine = input(.key(key: key, down: true)) && fine }
        for key in keys.reversed() { fine = input(.key(key: key, down: false)) && fine }
        await pause(0.2)
        return fine
    }

    func type(_ text: String) async -> Bool {
        await judgeKeyboard()
        var fine = true
        for character in text {
            fine = input(.text(grapheme: String(character))) && fine
            await pause(0.012)
        }
        await pause(0.2)
        return fine
    }

    func window() async -> WindowInfo? {
        (try? await ask(.activeWindow, WindowInfo.self)) ?? nil
    }

    func elements() async -> [Element] {
        ((try? await ask(.elements(limit: 200), [Element].self)) ?? nil) ?? []
    }

    /// `below`: only what lies further down than this, such as the page below a browser's own bar.
    func element(_ role: String, named name: String? = nil, below: Double = -.infinity) async -> Element? {
        await elements().first {
            $0.role.contains(role) && (name == nil || $0.name == name) && ($0.bounds?.y ?? -.infinity) > below
        }
    }

    func until(_ limit: Double, _ done: () async -> Bool) async -> Bool {
        let end = CFAbsoluteTimeGetCurrent() + limit
        while CFAbsoluteTimeGetCurrent() < end {
            if await done() { return true }
            await pause(0.1)
        }
        return false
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

    var userState: (active: Bool, key: Bool, f19: Int, foreign: Int, sent: Int, arrived: Int, presses: Int, held: Int) {
        let parts = ((try? String(contentsOfFile: directory + "/user-state", encoding: .utf8)) ?? "").split(separator: " ")
        guard parts.count == 8 else { return (false, false, 0, 0, 0, 0, 0, 0) }
        let number = { (index: Int) in Int(parts[index]) ?? 0 }
        return (parts[0] == "true", parts[1] == "true", number(2), number(3), number(4), number(5), number(6), number(7))
    }

    var commands = 0

    /// Tells the stand-in what to do next.
    func user(_ command: String) {
        commands += 1
        try? "\(commands) \(command)".write(toFile: directory + "/user-command", atomically: true, encoding: .utf8)
    }

    var userIsInFront: Bool {
        let state = userState
        return frontmost.frontmostPID == userPID && state.active && state.key
    }

    /// Said when something is wrong with it.
    var userDetail: String {
        let state = userState
        return userIsInFront ? "" : "front \(frontmost.frontmostPID ?? 0), user \(userPID) active \(state.active) key \(state.key)"
    }

    /// Whether a click in the middle of the application's window there would reach that application.
    func isOnTop(_ pid: Int32) -> Bool {
        guard let own = desktop.own,
              let window = listed().first(where: { $0.pid == pid && $0.layer == 0 && own.bounds.contains($0.bounds.origin.point) }) else {
            return false
        }
        let middle = Point(x: window.bounds.midX, y: window.bounds.midY)
        return MacAgentInputSystem.owner(at: middle, ignoring: [])?.pid == pid
    }

    /// How long the stand-in was without the keyboard since a line of its log.
    func lostFront(since line: Int) -> (times: Int, ms: Int) {
        let lines = ((try? String(contentsOfFile: directory + "/user-events.log", encoding: .utf8)) ?? "")
            .split(separator: "\n").dropFirst(line)
        var total = 0.0, begun: Double?, times = 0
        for entry in lines {
            let parts = entry.split(separator: " ")
            guard parts.count == 2, let at = Double(parts[1]) else { continue }
            if parts[0] == "resign", begun == nil {
                begun = at
                times += 1
            } else if parts[0] == "become", let start = begun {
                total += at - start
                begun = nil
            }
        }
        if begun != nil { return (times, -1) }
        return (times, Int((total * 1000).rounded()))
    }

    var eventLines: Int {
        ((try? String(contentsOfFile: directory + "/user-events.log", encoding: .utf8)) ?? "").split(separator: "\n").count
    }

    func ownerIsBack() -> Bool {
        guard watchesOwner else { return false }
        return mouseIdle() < CFAbsoluteTimeGetCurrent() - began || userState.foreign > 0
    }

    /// The owner's windows, by number. None of them may have moved in the end.
    func ownersWindows(besides pids: Set<Int32>) -> [UInt32: CGRect] {
        // Also those on another Space or behind a screen saver.
        let theirs = listed(.optionAll).filter { $0.layer == 0 && !pids.contains($0.pid) && $0.bounds.width > 100 && $0.bounds.height > 100 }
        return Dictionary(theirs.map { ($0.id, $0.bounds) }, uniquingKeysWith: { first, _ in first })
    }

    func f19() async -> Bool {
        guard frontmost.frontmostPID == userPID else { return false }
        let before = userState.f19
        let source = CGEventSource(stateID: .combinedSessionState)
        for down in [true, false] {
            guard let event = CGEvent(keyboardEventSource: source, virtualKey: 80, keyDown: down) else { return false }
            event.setIntegerValueField(.eventSourceUserData, value: mark)
            event.post(tap: .cghidEventTap)
            usleep(15_000)
        }
        await pause(0.4)
        return userState.f19 == before + 1
    }

    func savePicture(_ frame: CapturedFrame, to path: String) {
        guard let provider = CGDataProvider(data: frame.pixels as CFData),
              let image = CGImage(
                  width: Int(frame.width), height: Int(frame.height), bitsPerComponent: 8, bitsPerPixel: 32,
                  bytesPerRow: Int(frame.stride), space: CGColorSpaceCreateDeviceRGB(),
                  bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue),
                  provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent
              ),
              let destination = CGImageDestinationCreateWithURL(URL(fileURLWithPath: path) as CFURL, "public.png" as CFString, 1, nil) else {
            return
        }
        CGImageDestinationAddImage(destination, image, nil)
        CGImageDestinationFinalize(destination)
    }

    // MARK: The round

    func run() async {
        try? FileManager.default.createDirectory(atPath: directory, withIntermediateDirectories: true)
        try? page.write(toFile: directory + "/page.html", atomically: true, encoding: .utf8)
        guard await begin() else { return await finish(apps: []) }
        var ours: Set<Int32> = [userPID, ProcessInfo.processInfo.processIdentifier]
        let before = ownersWindows(besides: ours)
        let realDisplays = ((try? await ask(.displays, [DisplayInfo].self)) ?? nil) ?? []
        note("round \(round): \(before.count) windows of the owner, \(realDisplays.count) real displays, front was \(previousFront)")

        // Going there.
        var start = CFAbsoluteTimeGetCurrent()
        do {
            try await send(.switchDesktop(to: .own))
        } catch {
            check("switch to its own desktop", false, "\(error)")
            return await finish(apps: [])
        }
        let switchMs = Int((CFAbsoluteTimeGetCurrent() - start) * 1000)
        let own = desktop.own
        let there = ((try? await ask(.displays, [DisplayInfo].self)) ?? nil) ?? []
        check("switch to its own desktop", own != nil && desktop.isAway, "\(switchMs) ms")
        check("there the core sees one display, below the menu bar",
              there.count == 1 && there.first?.bounds == own?.work && there.first?.primary == true,
              "\(there.first.map { "\($0.bounds)" } ?? "-")")
        if let own {
            let real = realDisplays.map(\.bounds)
            check("the display touches no real one along an edge", !real.contains { AgentDisplayPlacement.sharesEdge($0, own.bounds) },
                  "at \(Int(own.bounds.x)),\(Int(own.bounds.y)), menu bar \(Int(own.work.y - own.bounds.y))")
        }
        check("the user is still in front", userIsInFront)

        // Looking.
        do {
            try await send(.startCapture(options: CaptureOptions(maxFps: 10, excludedApps: [])))
        } catch {
            check("recording there", false, "\(error)")
        }
        _ = await until(4) { self.frames.count > 0 }
        if let frame = frames.last, let own {
            check("the picture is of that display below its menu bar",
                  Double(frame.width) == own.work.w && Double(frame.height) == own.work.h && frame.cursor == nil,
                  "\(frame.width)x\(frame.height)")
        } else {
            check("the picture is of that display below its menu bar", false, "no picture")
        }

        // TextEdit: launched for the agent.
        var apps: [Int32] = []
        // FSP_ONLY names the parts to try, to look into one of them.
        let only = ProcessInfo.processInfo.environment["FSP_ONLY"]
        let wanted = { (part: String) in only?.contains(part) ?? true }
        if wanted("textedit"), !ownerIsBack() { await textEdit(&apps, &ours) }
        if wanted("safari"), !ownerIsBack() { await safari(&apps) }
        if wanted("chrome"), !ownerIsBack() { await chrome(&apps, &ours) }

        if let frame = frames.last { savePicture(frame, to: directory + "/own-desktop-\(round).png") }
        var keys = 0
        if wanted("keys") {
            for _ in 0..<3 where !ownerIsBack() { if await f19() { keys += 1 } }
            check("keys the usual way reach the user, three times", keys == 3, "\(keys)/3")
        }

        // Back and forth.
        if !ownerIsBack() {
            await send(quietly: .stopCapture)
            let fine = (try? await send(.switchDesktop(to: .user))) != nil
            let here = ((try? await ask(.displays, [DisplayInfo].self)) ?? nil) ?? []
            check("back on the user's desktop there are only the real displays",
                  fine && here.map(\.id) == realDisplays.map(\.id) && !desktop.isAway, "\(here.count)")
            start = CFAbsoluteTimeGetCurrent()
            let again = (try? await send(.switchDesktop(to: .own))) != nil
            check("and there again", again && desktop.isAway, "\(Int((CFAbsoluteTimeGetCurrent() - start) * 1000)) ms")
        }
        if wanted("pointer"), !ownerIsBack() { await pointer() }

        // The end.
        start = CFAbsoluteTimeGetCurrent()
        await send(quietly: .stopCapture)
        await send(quietly: .closeOwnDesktop)
        let closeMs = Int((CFAbsoluteTimeGetCurrent() - start) * 1000)
        await pause(0.5)
        var online = [CGDirectDisplayID](repeating: 0, count: 16)
        var count: UInt32 = 0
        CGGetActiveDisplayList(16, &online, &count)
        check("its desktop is closed, and the display gone",
              desktop.own == nil && !desktop.isAway && AgentDisplay.currentID == nil && Int(count) == realDisplays.count,
              "\(closeMs) ms")
        let left = apps.filter { pid in NSRunningApplication(processIdentifier: pid).map { !$0.isTerminated } ?? false }
        check("what was launched for it has quit", left.isEmpty, left.isEmpty ? "" : "still running: \(left)")
        let after = ownersWindows(besides: ours.union(apps))
        let moved = before.filter { id, frame in after[id].map { $0 != frame } ?? false }
        check("no window of the owner has moved", moved.isEmpty, "\(moved.count) of \(before.count) moved, \(before.count - before.keys.filter { after[$0] != nil }.count) gone")
        check("the user was in front to the end", userIsInFront, "foreign keys \(userState.foreign) \(userDetail)")
        await finish(apps: apps)
    }

    func send(quietly request: HostRequest) async {
        _ = try? await send(request)
    }

    func textEdit(_ apps: inout [Int32], _ ours: inout Set<Int32>) async {
        let running = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.TextEdit")
        guard running.isEmpty else {
            note("TextEdit runs for the owner. Left out.")
            return
        }
        let line = eventLines
        let start = CFAbsoluteTimeGetCurrent()
        do {
            try await send(.openApp(name: "TextEdit"))
        } catch {
            return check("TextEdit opens there", false, "\(error)")
        }
        let ms = Int((CFAbsoluteTimeGetCurrent() - start) * 1000)
        guard let pid = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.TextEdit").first?.processIdentifier,
              let own = desktop.own else {
            return check("TextEdit opens there", false, "not running")
        }
        apps.append(pid)
        ours.insert(pid)
        let windows = listed().filter { $0.pid == pid && $0.layer == 0 }
        let lost = lostFront(since: line)
        check("TextEdit opens there", !windows.isEmpty && windows.allSatisfy { own.bounds.contains($0.bounds.origin.point) },
              "\(ms) ms, user without keyboard \(lost.times)x \(lost.ms) ms")
        check("the user is in front after it", userIsInFront)
        // A document of its own. TextEdit may show its panel for opening one first, and that has a button for it.
        var made = false
        note("TextEdit first shows: \((await window())?.title ?? "-"); \(await elements().map { "\($0.role):\($0.name)" }.prefix(10).joined(separator: ", "))")
        if await element("text_area") == nil {
            if let new = await element("button", named: "New Document"), let bounds = new.bounds {
                made = await click(bounds.center)
            } else {
                made = await press(["mod", "n"])
            }
        }
        _ = await until(3) { await self.element("text_area") != nil }
        guard let area = await element("text_area"), let place = area.bounds else {
            let seen = await elements().map { "\($0.role):\($0.name)" }.prefix(12).joined(separator: ", ")
            let places = listed().filter { $0.pid == pid && $0.layer == 0 }.map { "\(Int($0.bounds.minX)),\(Int($0.bounds.minY)) \(Int($0.bounds.width))x\(Int($0.bounds.height))" }
            return check("TextEdit has a document to write in", false, "new: \(made), window: \((await window())?.title ?? "-"), sees: \(seen), windows: \(places)")
        }
        let text = "written on its own desktop, round \(round)"
        let clicked = await click(place.center)
        let typed = await type(text)
        check("click and type in TextEdit", clicked && typed)
        // Saving, all by keyboard: name, folder, and yes.
        let name = "fsdesk-\(round)-\(Int(Notes.timestamp()))"
        _ = await press(["mod", "s"])
        await pause(1.2)
        _ = await type(name)
        _ = await press(["mod", "shift", "g"])
        await pause(1.0)
        _ = await type(directory)
        _ = await press(["enter"])
        await pause(1.0)
        _ = await press(["enter"])
        let saved = await until(4) {
            (try? FileManager.default.contentsOfDirectory(atPath: directory))?.contains { $0.hasPrefix(name) } ?? false
        }
        let file = (try? FileManager.default.contentsOfDirectory(atPath: directory))?.first { $0.hasPrefix(name) }
        let content = file.flatMap { try? String(contentsOfFile: directory + "/" + $0, encoding: .utf8) } ?? ""
        check("a file is saved from there", saved && content.contains(text), file ?? "no file")
        // A pop-up menu of its toolbar.
        let popUps = await elements().filter { $0.role.contains("pop_up") || $0.role.contains("menu_button") }
        if let popUp = popUps.first, let bounds = popUp.bounds {
            let known = Set(listed().filter { $0.pid == pid }.map(\.id))
            _ = await click(bounds.center)
            await pause(0.5)
            if let menu = listed().first(where: { $0.pid == pid && !known.contains($0.id) }) {
                let onIts = own.bounds.contains(CGPoint(x: menu.bounds.midX, y: menu.bounds.midY).point)
                let item = Point(x: menu.bounds.midX, y: menu.bounds.minY + menu.bounds.height * 0.5)
                let chosen = await click(item)
                await pause(0.4)
                let closed = !listed().contains { $0.id == menu.id }
                if !closed { _ = await press(["escape"]) }
                check("a pop-up menu opens there and takes a click", onIts && chosen && closed,
                      "menu at \(Int(menu.bounds.minX)),\(Int(menu.bounds.minY)), closed \(closed)")
            } else {
                check("a pop-up menu opens there and takes a click", false, "no menu window")
            }
        } else {
            note("TextEdit shows no pop-up button. Left out.")
        }
        check("the user is in front after TextEdit", userIsInFront, userDetail)
    }

    func safari(_ apps: inout [Int32]) async {
        let running = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.Safari").first
        if let running, frontmost.frontmostPID == running.processIdentifier {
            note("The owner has Safari in front. Left out.")
            return
        }
        let theirs = Set(listed(.optionAll).filter { $0.pid == running?.processIdentifier && $0.layer == 0 }.map(\.id))
        let line = eventLines
        let start = CFAbsoluteTimeGetCurrent()
        do {
            try await send(.openApp(name: "Safari"))
        } catch {
            return check("Safari opens a new window there", false, "\(error)")
        }
        let ms = Int((CFAbsoluteTimeGetCurrent() - start) * 1000)
        guard let own = desktop.own,
              let pid = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.Safari").first?.processIdentifier else {
            return
        }
        if running == nil { apps.append(pid) }
        let new = listed().filter { $0.pid == pid && $0.layer == 0 && !theirs.contains($0.id) && $0.bounds.height > 100 }
        let lost = lostFront(since: line)
        // Started anew it may open more than one, and all of them are for the agent then.
        check("Safari opens a new window there",
              !new.isEmpty && (running == nil || new.count == 1) && new.allSatisfy { own.bounds.contains($0.bounds.origin.point) },
              "\(ms) ms, \(new.count) new, user without keyboard \(lost.times)x \(lost.ms) ms")
        check("the user is in front after it", userIsInFront, userDetail)
        check("Safari's window lies on top there", isOnTop(pid))
        // Started anew it may have brought back windows of the owner. Then nothing is typed there.
        guard new.count == 1 else { return note("Safari has \(new.count) windows there. Nothing is typed into them.") }
        // Only a local file, in that new window.
        _ = await press(["mod", "l"])
        _ = await type("file://" + directory + "/page.html")
        _ = await press(["enter"])
        let loaded = await until(5) { (await self.window())?.title.contains("FSP") ?? false }
        check("keys reach Safari's new window", loaded, (await window())?.title ?? "-")
        if loaded, let button = await element("button", named: "FSPButton"), let bounds = button.bounds {
            _ = await click(bounds.center)
            let counted = await until(3) { (await self.window())?.title.contains("b=1") ?? false }
            check("a click reaches Safari's page", counted, (await window())?.title ?? "-")
        }
    }

    func chrome(_ apps: inout [Int32], _ ours: inout Set<Int32>) async {
        guard NSRunningApplication.runningApplications(withBundleIdentifier: "com.google.Chrome").isEmpty else {
            note("Chrome runs for the owner. Left out.")
            return
        }
        let line = eventLines
        let start = CFAbsoluteTimeGetCurrent()
        do {
            try await send(.openApp(name: "Google Chrome"))
        } catch {
            return check("Chrome opens there", false, "\(error)")
        }
        let ms = Int((CFAbsoluteTimeGetCurrent() - start) * 1000)
        guard let pid = NSRunningApplication.runningApplications(withBundleIdentifier: "com.google.Chrome").first?.processIdentifier,
              let own = desktop.own else {
            return check("Chrome opens there", false, "not running")
        }
        apps.append(pid)
        ours.insert(pid)
        let windows = listed().filter { $0.pid == pid && $0.layer == 0 && $0.bounds.height > 100 }
        let lost = lostFront(since: line)
        check("Chrome opens there", !windows.isEmpty && windows.allSatisfy { own.bounds.contains($0.bounds.origin.point) },
              "\(ms) ms, user without keyboard \(lost.times)x \(lost.ms) ms")
        check("the user is in front after it", userIsInFront)
        let title: () async -> String = { (await self.window())?.title ?? "" }
        _ = await until(6) { await title().contains("fps=") }
        check("Chrome's window lies on top there", isOnTop(pid))
        check("Chrome draws there at full speed", await until(3) { let now = await title(); return now.contains("fps=6") || now.contains("fps=5") }, await title())
        _ = await until(4) { await self.element("button", named: "FSPButton") != nil }
        if let button = await element("button", named: "FSPButton"), let bounds = button.bounds {
            _ = await click(bounds.center)
            check("a click reaches Chrome's page", await until(3) { await title().contains("b=1") }, await title())
        } else {
            check("a click reaches Chrome's page", false, "no button found")
        }
        let top = (await element("button", named: "FSPButton"))?.bounds?.y ?? 0
        if let field = await element("text_field", below: top), let bounds = field.bounds {
            let clicked = await click(bounds.center)
            let typed = await type("abc")
            check("typing reaches Chrome's page", await until(3) { await title().contains("t=abc") },
                  "\(await title()) clicked \(clicked) typed \(typed)")
        } else {
            check("typing reaches Chrome's page", false, "no field found")
        }
        // The list of the page lies 129 points below the middle of its button.
        let select = (await element("button", named: "FSPButton"))?.bounds.map {
            Rect(x: $0.center.x - 1, y: $0.center.y + 128, w: 2, h: 2)
        }
        if let bounds = select {
            let known = Set(listed().filter { $0.pid == pid }.map(\.id))
            _ = await click(bounds.center)
            await pause(0.6)
            if let menu = listed().first(where: { $0.pid == pid && !known.contains($0.id) }) {
                // A model takes seconds for its next step, and the menu is open meanwhile.
                let state = userState
                let reached = await f19()
                note("while a menu is open there: user active \(state.active), key \(state.key), their key reached them: \(reached)")
                _ = await click(Point(x: menu.bounds.midX, y: menu.bounds.midY))
                let chosen = await until(3) { await title().contains("s=beta") }
                if !chosen { _ = await press(["escape"]) }
                check("Chrome's pop-up menu opens there and takes a click",
                      chosen && own.bounds.contains(CGPoint(x: menu.bounds.midX, y: menu.bounds.midY).point),
                      "\(await title()) menu at \(Int(menu.bounds.minX)),\(Int(menu.bounds.minY)) \(Int(menu.bounds.width))x\(Int(menu.bounds.height))")
            } else {
                check("Chrome's pop-up menu opens there and takes a click", false, "no menu window")
            }
        }
        check("the user is in front after Chrome", userIsInFront, userDetail)
    }

    // MARK: Menus and the user's keys

    func menuRun() async {
        try? page.write(toFile: directory + "/page.html", atomically: true, encoding: .utf8)
        guard await begin() else { return await end() }
        watchesOwner = false
        defer { print("front now \(NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0), before \(previousFront)") }
        guard (try? await send(.switchDesktop(to: .own))) != nil, (try? await send(.openApp(name: "Google Chrome"))) != nil,
              let pid = NSRunningApplication.runningApplications(withBundleIdentifier: "com.google.Chrome").first?.processIdentifier else {
            print("Chrome did not open there.")
            await send(quietly: .closeOwnDesktop)
            return await end()
        }
        let title: () async -> String = { (await self.window())?.title ?? "" }
        _ = await until(6) { await self.element("button", named: "FSPButton") != nil }
        let known = Set(listed().filter { $0.pid == pid }.map(\.id))
        let menu = { listed().first { $0.pid == pid && !known.contains($0.id) && $0.layer == HitWindow.popUpMenuLayer } }
        let open = { () async -> Bool in
            guard let button = await self.element("button", named: "FSPButton")?.bounds else { return false }
            _ = await self.click(Point(x: button.center.x, y: button.center.y + 129))
            return await self.until(1.5) { menu() != nil }
        }
        // Ten letters, five a second, while the agent's menu is open.
        for round in 1...5 {
            guard await open() else { print("keys \(round): the menu did not open [\(await title())]"); continue }
            let line = eventLines
            let before = userState
            user("burst 10")
            let closedAfter = CFAbsoluteTimeGetCurrent()
            var closed: Double?
            _ = await until(2.8) {
                if closed == nil, menu() == nil { closed = CFAbsoluteTimeGetCurrent() - closedAfter }
                return false
            }
            let after = userState
            let lost = lostFront(since: line)
            print("keys \(round): sent \(after.sent - before.sent), arrived \(after.arrived - before.arrived); menu closed after \(closed.map { String(format: "%.2f s", $0) } ?? "never"); user key before \(before.key), after \(after.key), without keyboard since the burst \(lost.times)x \(lost.ms) ms")
            if menu() != nil { _ = await press(["escape"]) }
            await pause(0.5)
        }
        // The user's next click.
        for round in 1...3 {
            guard await open() else { print("click \(round): the menu did not open"); continue }
            let before = userState
            user("click")
            await pause(1.0)
            let after = userState
            print("click \(round): the user's click arrived in their window: \(after.presses - before.presses) of 1; menu open afterwards: \(menu() != nil); user key \(after.key)")
            if menu() != nil { _ = await press(["escape"]) }
            await pause(0.5)
        }
        // Nobody types.
        if await open() {
            let start = CFAbsoluteTimeGetCurrent()
            let closed = await until(9) { menu() == nil }
            print("alone: closed by itself \(closed) after \(String(format: "%.1f", CFAbsoluteTimeGetCurrent() - start)) s; user key \(userState.key)")
            if !closed { _ = await press(["escape"]) }
        }
        await send(quietly: .closeOwnDesktop)
        await pause(0.5)
        let left = NSRunningApplication(processIdentifier: pid).map { !$0.isTerminated } ?? false
        print("Chrome still running: \(left)")
        await end()
    }

    // MARK: A task for the real agent

    func say(_ began: Double, _ event: [String: Any]) {
        let line: [String: Any] = ["ms": Int((CFAbsoluteTimeGetCurrent() - began) * 1000), "event": event]
        if let data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys, .withoutEscapingSlashes]),
           let text = String(data: data, encoding: .utf8) {
            print(text)
            fflush(stdout)
        }
    }

    func taskRun(_ text: String, alone: Bool, limit: Double) async {
        #if FREESKY_LINK_CORE
        if alone {
            previousFront = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
            let keyIdle = CGEventSource.secondsSinceLastEventType(.hidSystemState, eventType: .keyDown)
            guard min(mouseIdle(), keyIdle) >= 60 else { return print("The owner is at the Mac. Not started.") }
            listen()
        } else {
            guard await begin() else { return await end() }
        }
        watchesOwner = false
        guard let core = try? NativeCore(configDir: directory, host: dispatcher) else {
            print("The core did not start.")
            return alone ? () : await end()
        }
        self.core = core
        let frames = self.frames
        dispatcher.setStreamSinks(onFrame: { core.pushFrame($0); frames.take($0) }, onAudio: { _ in })
        let began = CFAbsoluteTimeGetCurrent()
        let line = eventLines
        let typed = userState
        if !alone { user("type on") }
        var steps = 0, wasThere = false, finished = false, worked = false, answer = ""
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
            case .ownDesktop(let open, let current):
                wasThere = wasThere || current
                say(began, ["own_desktop": current, "open": open])
            case .question(let text):
                say(began, ["question": text])
            case .problem(let message, let hint):
                say(began, ["problem": message, "hint": hint ?? ""])
            case .capabilities(let capabilities):
                say(began, ["own_desktop_possible": capabilities.ownDesktop])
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
        let seconds = CFAbsoluteTimeGetCurrent() - began
        if !alone { user("type off") }
        await pause(0.4)
        let now = userState
        let lost = lostFront(since: line)
        _ = core.send(.deactivate)
        _ = core.send(.closeOwnDesktop)
        _ = await until(8) { self.desktop.own == nil }
        say(began, ["summary": [
            "desktop": wasThere ? "own" : "user", "finished": finished, "seconds": Int(seconds), "steps": steps,
            "answer": answer, "letters_sent": now.sent - typed.sent, "letters_arrived": now.arrived - typed.arrived,
            "letters_held_back": now.held - typed.held, "user_not_front_or_key_times": lost.times,
            "user_not_front_or_key_ms": lost.ms, "desktop_closed": desktop.own == nil,
        ] as [String: Any]])
        core.shutdown()
        if !alone { await end() } else { monitor.stop() }
        #else
        print("Built without the core.")
        #endif
    }

    /// Whether the user's pointer can get onto the agent's display, and whether it is brought back.
    func pointer() async {
        guard let own = desktop.own, let home = CGEvent(source: nil)?.location else { return }
        // From here on the pointer moves, and that is not the owner.
        watchesOwner = false
        let isThere: () -> Bool = { (CGEvent(source: nil)?.location).map { own.bounds.contains($0.point) } ?? false }
        var stays: [Int] = []
        for _ in 0..<3 {
            CGWarpMouseCursorPosition(CGPoint(x: own.bounds.x + own.bounds.w / 2, y: own.bounds.y + own.bounds.h / 2))
            let start = CFAbsoluteTimeGetCurrent()
            while isThere(), CFAbsoluteTimeGetCurrent() - start < 1 { usleep(2_000) }
            stays.append(Int((CFAbsoluteTimeGetCurrent() - start) * 1000))
        }
        check("a pointer put on its display is brought back", !isThere() && stays.allSatisfy { $0 < 500 }, "after \(stays) ms")
        // Pushed into the corner where the two displays meet, as a hand on the mouse would.
        let corner = CGPoint(
            x: own.bounds.x < 0 ? own.bounds.x + own.bounds.w : own.bounds.x,
            y: own.bounds.y < 0 ? own.bounds.y + own.bounds.h : own.bounds.y
        )
        let (dx, dy): (CGFloat, CGFloat) = (own.bounds.x < corner.x ? -1 : 1, own.bounds.y < corner.y ? -1 : 1)
        var entered = 0, longest = 0.0
        for _ in 0..<3 {
            var gotIn = false
            CGWarpMouseCursorPosition(CGPoint(x: corner.x - dx * 12, y: corner.y - dy * 12))
            usleep(60_000)
            var since: Double?
            for step in 0..<40 {
                let at = CGPoint(x: corner.x - dx * 12 + dx * CGFloat(step), y: corner.y - dy * 12 + dy * CGFloat(step))
                if let event = CGEvent(mouseEventSource: CGEventSource(stateID: .hidSystemState), mouseType: .mouseMoved, mouseCursorPosition: at, mouseButton: .left) {
                    event.setIntegerValueField(.mouseEventDeltaX, value: Int64(dx))
                    event.setIntegerValueField(.mouseEventDeltaY, value: Int64(dy))
                    event.post(tap: .cghidEventTap)
                }
                usleep(4_000)
                if isThere() {
                    gotIn = true
                    if since == nil { since = CFAbsoluteTimeGetCurrent() }
                } else if let begun = since {
                    longest = max(longest, CFAbsoluteTimeGetCurrent() - begun)
                    since = nil
                }
            }
            let start = CFAbsoluteTimeGetCurrent()
            while isThere(), CFAbsoluteTimeGetCurrent() - start < 1 { usleep(2_000) }
            if let begun = since { longest = max(longest, CFAbsoluteTimeGetCurrent() - begun) }
            if gotIn { entered += 1 }
        }
        check("pushed into the corner it does not stay there", !isThere(), "got in \(entered) of 3 times, at most \(Int(longest * 1000)) ms")
        CGWarpMouseCursorPosition(home)
        CGAssociateMouseAndMouseCursorPosition(1)
    }

    func finish(apps: [Int32]) async {
        await send(quietly: .stopCapture)
        await send(quietly: .closeOwnDesktop)
        // The stand-in gives the front place back to who had it, if that still runs.
        user("quit \(previousFront)")
        await pause(1.2)
        if user?.isRunning == true { user?.terminate() }
        monitor.stop()
        let back = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
        print("\nround \(round): \(passed) passed, \(failed.count) failed\(failed.isEmpty ? "" : ": " + failed.joined(separator: "; "))")
        print("front now \(back), before \(previousFront). Owner came back: \(ownerIsBack())")
    }
}

extension CGPoint {
    var point: Point { Point(x: x, y: y) }
}

let application = NSApplication.shared
if arguments[1] == "user" {
    application.setActivationPolicy(.regular)
    let user = MainActor.assumeIsolated { User() }
    application.delegate = user
    application.run()
} else {
    application.setActivationPolicy(.accessory)
    var rest = Array(arguments.dropFirst(3))
    let mode = arguments[1]
    var alone = false, limit = 150.0
    while let first = rest.first, first.hasPrefix("--") {
        rest.removeFirst()
        if first == "--alone" { alone = true }
        if first == "--limit", let seconds = rest.first.flatMap(Double.init) { limit = seconds; rest.removeFirst() }
    }
    let text = rest.joined(separator: " ")
    let probe = MainActor.assumeIsolated { Probe(round: mode == "run" ? (rest.first ?? "1") : mode, withPage: mode != "task") }
    Task.detached {
        switch mode {
        case "menu": await probe.menuRun()
        case "task": await probe.taskRun(text, alone: alone, limit: limit)
        default: await probe.run()
        }
        exit(0)
    }
    // Whatever happens, it does not stay.
    DispatchQueue.main.asyncAfter(deadline: .now() + (mode == "task" ? limit + 40 : 170)) { exit(3) }
    application.run()
}
