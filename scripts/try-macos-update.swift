// Watches, for try-macos-update.sh, what programs from the given folders do to whoever sits at this Mac, and says each
// thing once: a window, the keyboard, the microphone. Also a password dialog, whoever has asked for it.
// `quit PID` tells a program to quit instead, as macOS does it. A signal would not even ask it.
import AppKit
import CoreAudio

if CommandLine.arguments.count == 3, CommandLine.arguments[1] == "quit", let pid = pid_t(CommandLine.arguments[2]) {
    exit(NSRunningApplication(processIdentifier: pid)?.terminate() == true ? 0 : 1)
}

setvbuf(stdout, nil, _IOLBF, 0)
let folders = CommandLine.arguments.dropFirst()
var said: Set<String> = []
func say(_ text: String) { if said.insert(text).inserted { print(text) } }

/// Those from the folders, with their names.
func programs() -> [pid_t: String] {
    var pids = [pid_t](repeating: 0, count: 8192)
    let count = Int(proc_listallpids(&pids, Int32(pids.count * MemoryLayout<pid_t>.size)))
    var found: [pid_t: String] = [:]
    for pid in pids.prefix(count) {
        var buffer = [CChar](repeating: 0, count: 4096)
        guard proc_pidpath(pid, &buffer, UInt32(buffer.count)) > 0 else { continue }
        let path = String(cString: buffer)
        if folders.contains(where: { path.hasPrefix($0 + "/") }) { found[pid] = (path as NSString).lastPathComponent }
    }
    return found
}

func number(_ object: AudioObjectID, _ selector: AudioObjectPropertySelector, about pid: pid_t? = nil) -> UInt32? {
    var address = AudioObjectPropertyAddress(
        mSelector: selector, mScope: kAudioObjectPropertyScopeGlobal, mElement: kAudioObjectPropertyElementMain
    )
    var (result, size) = (UInt32(0), UInt32(MemoryLayout<UInt32>.size))
    let status = if var pid {
        AudioObjectGetPropertyData(object, &address, UInt32(MemoryLayout<pid_t>.size), &pid, &size, &result)
    } else {
        AudioObjectGetPropertyData(object, &address, 0, nil, &size, &result)
    }
    return status == noErr ? result : nil
}

func hears(_ pid: pid_t) -> Bool {
    let system = AudioObjectID(kAudioObjectSystemObject)
    guard let process = number(system, kAudioHardwarePropertyTranslatePIDToProcessObject, about: pid), process != 0
    else { return false }
    return number(process, kAudioProcessPropertyIsRunningInput) == 1
}

var (looks, others) = (0, 0)
signal(SIGTERM, SIG_IGN)
let end = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
end.setEventHandler {
    print("looked \(looks) times, saw \(others) windows of others")
    exit(0)
}
end.resume()
let timer = Timer(timeInterval: 0.05, repeats: true) { _ in
    looks += 1
    let ours = programs()
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as? [[CFString: Any]] ?? []
    for window in windows {
        let owner = window[kCGWindowOwnerName] as? String ?? ""
        if ["SecurityAgent", "coreautha", "universalAccessAuthWarn"].contains(owner) { say("password dialog: \(owner)") }
        guard let pid = window[kCGWindowOwnerPID] as? pid_t, let name = ours[pid] else {
            others += 1
            continue
        }
        // The icon in the menu bar.
        if window[kCGWindowLayer] as? Int == NSWindow.Level.statusBar.rawValue { continue }
        let bounds = window[kCGWindowBounds].flatMap { CGRect(dictionaryRepresentation: $0 as! CFDictionary) } ?? .zero
        say("window: \(name), \(Int(bounds.width)) x \(Int(bounds.height)), layer \(window[kCGWindowLayer] ?? "?"), alpha \(window[kCGWindowAlpha] ?? "?")")
    }
    if let front = NSWorkspace.shared.frontmostApplication, let name = ours[front.processIdentifier] { say("keyboard: \(name)") }
    for (pid, name) in ours where hears(pid) { say("microphone: \(name)") }
}
RunLoop.main.add(timer, forMode: .common)
RunLoop.main.run()
