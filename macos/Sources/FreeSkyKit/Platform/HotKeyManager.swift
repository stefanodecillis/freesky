import Carbon
import CoreGraphics
import Foundation

public struct ShortcutModifiers: OptionSet, Equatable, Hashable, Sendable {
    public let rawValue: UInt32

    public init(rawValue: UInt32) {
        self.rawValue = rawValue
    }

    public init(_ flags: CGEventFlags) {
        self = []
        if flags.contains(.maskCommand) { insert(.command) }
        if flags.contains(.maskControl) { insert(.control) }
        if flags.contains(.maskAlternate) { insert(.option) }
        if flags.contains(.maskShift) { insert(.shift) }
    }

    public static let command = ShortcutModifiers(rawValue: 1 << 0)
    public static let control = ShortcutModifiers(rawValue: 1 << 1)
    public static let option = ShortcutModifiers(rawValue: 1 << 2)
    public static let shift = ShortcutModifiers(rawValue: 1 << 3)

    public var carbonFlags: UInt32 {
        var flags: UInt32 = 0
        if contains(.command) { flags |= UInt32(cmdKey) }
        if contains(.control) { flags |= UInt32(controlKey) }
        if contains(.option) { flags |= UInt32(optionKey) }
        if contains(.shift) { flags |= UInt32(shiftKey) }
        return flags
    }
}

public struct ShortcutSpec: Equatable, Hashable, Sendable {
    public let modifiers: ShortcutModifiers
    public let key: String

    public init(modifiers: ShortcutModifiers, key: String) {
        self.modifiers = modifiers
        self.key = key.lowercased()
    }

    public static func parse(_ raw: String) -> ShortcutSpec? {
        let parts = raw
            .split(separator: "+")
            .map { $0.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
            .filter { !$0.isEmpty }
        guard !parts.isEmpty else { return nil }

        var modifiers: ShortcutModifiers = []
        var keyPart: String?

        for part in parts {
            switch part {
            case "mod", "super", "cmd", "command":
                modifiers.insert(.command)
            case "ctrl", "control":
                modifiers.insert(.control)
            case "alt", "opt", "option":
                modifiers.insert(.option)
            case "shift":
                modifiers.insert(.shift)
            default:
                if keyPart != nil {
                    return nil
                }
                keyPart = part
            }
        }

        guard let key = keyPart, !modifiers.isEmpty else {
            return nil
        }
        return ShortcutSpec(modifiers: modifiers, key: key)
    }

    private static let keysWithoutLetters: [UInt16: String] = [
        UInt16(kVK_Space): "space", UInt16(kVK_Return): "enter", UInt16(kVK_ANSI_KeypadEnter): "enter",
        UInt16(kVK_Tab): "tab", UInt16(kVK_Escape): "escape", UInt16(kVK_Delete): "backspace",
        UInt16(kVK_ForwardDelete): "delete", UInt16(kVK_UpArrow): "up", UInt16(kVK_DownArrow): "down",
        UInt16(kVK_LeftArrow): "left", UInt16(kVK_RightArrow): "right", UInt16(kVK_Home): "home",
        UInt16(kVK_End): "end", UInt16(kVK_PageUp): "page_up", UInt16(kVK_PageDown): "page_down",
        UInt16(kVK_F1): "f1", UInt16(kVK_F2): "f2", UInt16(kVK_F3): "f3", UInt16(kVK_F4): "f4",
        UInt16(kVK_F5): "f5", UInt16(kVK_F6): "f6", UInt16(kVK_F7): "f7", UInt16(kVK_F8): "f8",
        UInt16(kVK_F9): "f9", UInt16(kVK_F10): "f10", UInt16(kVK_F11): "f11", UInt16(kVK_F12): "f12",
    ]

    /// From the keys somebody presses. `nil` if they would type something: a shortcut for every
    /// application needs Control, Option or Command.
    public static func pressed(
        keyCode: UInt16, modifiers: ShortcutModifiers, characters: String?
    ) -> ShortcutSpec? {
        guard !modifiers.subtracting(.shift).isEmpty else { return nil }
        if let name = keysWithoutLetters[keyCode] { return ShortcutSpec(modifiers: modifiers, key: name) }
        guard let characters, characters.count == 1, let letter = characters.unicodeScalars.first,
              !CharacterSet.whitespacesAndNewlines.union(.controlCharacters).contains(letter),
              // It separates the keys in the settings file.
              characters != "+" else { return nil }
        return ShortcutSpec(modifiers: modifiers, key: characters)
    }

    public var configString: String {
        var parts: [String] = []
        if modifiers.contains(.control) { parts.append("ctrl") }
        if modifiers.contains(.option) { parts.append("alt") }
        if modifiers.contains(.shift) { parts.append("shift") }
        if modifiers.contains(.command) { parts.append("mod") }
        parts.append(key)
        return parts.joined(separator: "+")
    }

    public var displaySymbols: String {
        var out = ""
        if modifiers.contains(.control) { out += "⌃" }
        if modifiers.contains(.option) { out += "⌥" }
        if modifiers.contains(.shift) { out += "⇧" }
        if modifiers.contains(.command) { out += "⌘" }
        out += Self.symbolForKey(key)
        return out
    }

    public var accessibleName: String {
        var parts: [String] = []
        if modifiers.contains(.control) { parts.append("Control") }
        if modifiers.contains(.option) { parts.append("Option") }
        if modifiers.contains(.shift) { parts.append("Shift") }
        if modifiers.contains(.command) { parts.append("Command") }
        parts.append(Self.spokenNameForKey(key))
        return parts.joined(separator: " ")
    }

    private static func symbolForKey(_ key: String) -> String {
        switch key {
        case "space": return "Space"
        case "escape": return "Esc"
        case "enter": return "↩"
        case "tab": return "⇥"
        case "backspace": return "⌫"
        case "delete": return "⌦"
        case "up": return "↑"
        case "down": return "↓"
        case "left": return "←"
        case "right": return "→"
        default: return key.uppercased()
        }
    }

    private static func spokenNameForKey(_ key: String) -> String {
        switch key {
        case "space": return "Space"
        case "escape": return "Escape"
        case "enter": return "Return"
        case "tab": return "Tab"
        case "backspace": return "Delete"
        case "delete": return "Forward Delete"
        case "up": return "Up Arrow"
        case "down": return "Down Arrow"
        case "left": return "Left Arrow"
        case "right": return "Right Arrow"
        default: return key.uppercased()
        }
    }
}

public enum HotKeySlot: UInt32, Equatable, Hashable, Sendable {
    case togglePanel = 1
    case emergencyStop = 2
    case toggleMicrophone = 3
}

public enum HotKeyRegistrationError: Error, Equatable, LocalizedError, Sendable {
    case invalidShortcut(String)
    case unmappedKey(String)
    case alreadyInUse(ShortcutSpec)
    case systemFailure(ShortcutSpec, OSStatus)

    public var errorDescription: String? {
        switch self {
        case .invalidShortcut(let raw):
            return "The shortcut \"\(raw)\" needs at least one modifier and a key. Choose another combination in Settings, General."
        case .unmappedKey(let key):
            return "The key \"\(key)\" is not available on the current keyboard layout. Choose another shortcut in Settings, General."
        case .alreadyInUse(let spec):
            return "The shortcut \(spec.accessibleName) is already used by FreeSky itself, another app or macOS. Choose a different combination in Settings, General."
        case .systemFailure(let spec, let status):
            return "Could not register \(spec.accessibleName) (system status \(status)). Choose a different combination in Settings, General."
        }
    }
}

public protocol HotKeyBackend: AnyObject, Sendable {
    func setHandler(_ handler: @escaping @Sendable (HotKeySlot) -> Void)
    func register(slot: HotKeySlot, keyCode: UInt32, carbonModifiers: UInt32) throws
    func unregister(slot: HotKeySlot)
}

/// Manages global shortcuts using `HotKeyBackend` and reports taken combinations clearly.
public final class HotKeyController: @unchecked Sendable {
    private struct Keys: Equatable {
        let keyCode: UInt16
        let modifiers: ShortcutModifiers
    }

    private let backend: any HotKeyBackend
    private let layout: any KeyboardLayoutProviding
    private let lock = NSLock()
    private var registered: [HotKeySlot: Keys] = [:]

    public init(backend: any HotKeyBackend, layout: any KeyboardLayoutProviding) {
        self.backend = backend
        self.layout = layout
    }

    public func setHandler(_ handler: @escaping @Sendable (HotKeySlot) -> Void) {
        backend.setHandler(handler)
    }

    /// Takes the keys the settings name, and returns what to tell the owner about those it did not get.
    public func register(_ general: General, isBarOpen: Bool) -> [String] {
        // One of them may want keys that another has only until now.
        unregisterAll()
        let wanted: [(HotKeySlot, String)] = [
            (.togglePanel, general.shortcut),
            (.emergencyStop, general.stopShortcut),
            (.toggleMicrophone, general.muteShortcut),
        ]
        let problems = wanted.compactMap { problem(registering: $0, shortcut: $1) }
        // Taken all the same, or the settings could not say that another of the three has these keys.
        if !isBarOpen { unregister(slot: .toggleMicrophone) }
        return problems
    }

    /// A closed FreeSky does not listen, so there is nothing to mute, and other apps may have the keys.
    public func barChanged(isOpen: Bool, _ general: General) -> String? {
        guard isOpen else {
            unregister(slot: .toggleMicrophone)
            return nil
        }
        return problem(registering: .toggleMicrophone, shortcut: general.muteShortcut)
    }

    /// Whether these keys mute or unmute just now.
    public func isMuteShortcut(keyCode: UInt16, modifiers: ShortcutModifiers) -> Bool {
        lock.withLock { registered[.toggleMicrophone] == Keys(keyCode: keyCode, modifiers: modifiers) }
    }

    private func problem(registering slot: HotKeySlot, shortcut: String) -> String? {
        do {
            try register(slot: slot, shortcut: shortcut)
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    public func register(slot: HotKeySlot, shortcut: String) throws {
        guard let spec = ShortcutSpec.parse(shortcut) else {
            throw HotKeyRegistrationError.invalidShortcut(shortcut)
        }
        guard let resolved = layout.resolve(keyName: spec.key) else {
            throw HotKeyRegistrationError.unmappedKey(spec.key)
        }

        lock.withLock {
            backend.unregister(slot: slot)
            registered.removeValue(forKey: slot)
        }

        do {
            try backend.register(
                slot: slot,
                keyCode: UInt32(resolved.keyCode),
                carbonModifiers: spec.modifiers.carbonFlags
            )
            lock.withLock {
                registered[slot] = Keys(keyCode: resolved.keyCode, modifiers: spec.modifiers)
            }
        } catch let error as HotKeyRegistrationError {
            throw error
        } catch let statusError as CarbonHotKeyError {
            if statusError.status == OSStatus(eventHotKeyExistsErr) {
                throw HotKeyRegistrationError.alreadyInUse(spec)
            }
            throw HotKeyRegistrationError.systemFailure(spec, statusError.status)
        }
    }

    private func unregister(slot: HotKeySlot) {
        lock.withLock {
            backend.unregister(slot: slot)
            registered.removeValue(forKey: slot)
        }
    }

    public func unregisterAll() {
        lock.withLock {
            for slot in registered.keys {
                backend.unregister(slot: slot)
            }
            registered.removeAll()
        }
    }
}

public struct CarbonHotKeyError: Error, Sendable {
    public let status: OSStatus
    public init(status: OSStatus) {
        self.status = status
    }
}

/// Real Carbon `RegisterEventHotKey` implementation. Compiled here; never invoked in tests.
public final class CarbonHotKeyBackend: HotKeyBackend, @unchecked Sendable {
    private static let signature: OSType = 0x4653_4B59 // 'FSKY'

    private final class CallbackBox: @unchecked Sendable {
        let lock = NSLock()
        var handler: (@Sendable (HotKeySlot) -> Void)?
    }

    private let lock = NSLock()
    private let callbackBox = CallbackBox()
    private var eventHandlerRef: EventHandlerRef?
    private var hotKeyRefs: [HotKeySlot: EventHotKeyRef] = [:]
    private var retainedBox: Unmanaged<CallbackBox>?

    public init() {}

    deinit {
        unregisterAllAndTearDown()
    }

    public func setHandler(_ handler: @escaping @Sendable (HotKeySlot) -> Void) {
        callbackBox.lock.withLock {
            callbackBox.handler = handler
        }
    }

    public func register(slot: HotKeySlot, keyCode: UInt32, carbonModifiers: UInt32) throws {
        try lock.withLock {
            try ensureEventHandlerLocked()
            if let existing = hotKeyRefs.removeValue(forKey: slot) {
                UnregisterEventHotKey(existing)
            }

            let hotKeyID = EventHotKeyID(signature: Self.signature, id: slot.rawValue)
            var ref: EventHotKeyRef?
            let status = RegisterEventHotKey(
                keyCode,
                carbonModifiers,
                hotKeyID,
                GetApplicationEventTarget(),
                0,
                &ref
            )
            guard status == noErr, let ref else {
                throw CarbonHotKeyError(status: status)
            }
            hotKeyRefs[slot] = ref
        }
    }

    public func unregister(slot: HotKeySlot) {
        lock.withLock {
            if let ref = hotKeyRefs.removeValue(forKey: slot) {
                UnregisterEventHotKey(ref)
            }
        }
    }

    private func ensureEventHandlerLocked() throws {
        guard eventHandlerRef == nil else { return }
        var eventSpec = EventTypeSpec(
            eventClass: OSType(kEventClassKeyboard),
            eventKind: UInt32(kEventHotKeyPressed)
        )
        let retained = Unmanaged.passRetained(callbackBox)
        var ref: EventHandlerRef?
        let status = InstallEventHandler(
            GetApplicationEventTarget(),
            CarbonHotKeyBackend.carbonCallback,
            1,
            &eventSpec,
            retained.toOpaque(),
            &ref
        )
        guard status == noErr, let ref else {
            retained.release()
            throw CarbonHotKeyError(status: status)
        }
        retainedBox = retained
        eventHandlerRef = ref
    }

    private func unregisterAllAndTearDown() {
        lock.withLock {
            for ref in hotKeyRefs.values {
                UnregisterEventHotKey(ref)
            }
            hotKeyRefs.removeAll()
            if let handler = eventHandlerRef {
                RemoveEventHandler(handler)
                eventHandlerRef = nil
            }
            retainedBox?.release()
            retainedBox = nil
        }
    }

    private static let carbonCallback: EventHandlerUPP = { _, eventRef, userData in
        guard let eventRef, let userData else { return OSStatus(eventNotHandledErr) }
        var hotKeyID = EventHotKeyID()
        let status = GetEventParameter(
            eventRef,
            EventParamName(kEventParamDirectObject),
            EventParamType(typeEventHotKeyID),
            nil,
            MemoryLayout<EventHotKeyID>.size,
            nil,
            &hotKeyID
        )
        guard status == noErr,
              hotKeyID.signature == CarbonHotKeyBackend.signature,
              let slot = HotKeySlot(rawValue: hotKeyID.id) else {
            return OSStatus(eventNotHandledErr)
        }
        let box = Unmanaged<CallbackBox>.fromOpaque(userData).takeUnretainedValue()
        let handler = box.lock.withLock { box.handler }
        handler?(slot)
        return noErr
    }
}
