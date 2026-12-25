import Carbon
import CoreGraphics
import Foundation

public struct ResolvedKey: Equatable, Hashable, Sendable {
    public let keyCode: UInt16
    public let needsShift: Bool
    public let isModifier: Bool
    public let modifierFlag: CGEventFlags

    public init(
        keyCode: UInt16,
        needsShift: Bool = false,
        isModifier: Bool = false,
        modifierFlag: CGEventFlags = []
    ) {
        self.keyCode = keyCode
        self.needsShift = needsShift
        self.isModifier = isModifier
        self.modifierFlag = modifierFlag
    }

    public func hash(into hasher: inout Hasher) {
        hasher.combine(keyCode)
        hasher.combine(needsShift)
        hasher.combine(isModifier)
        hasher.combine(modifierFlag.rawValue)
    }
}

public protocol KeyboardLayoutProviding: Sendable {
    func resolve(keyName: String) -> ResolvedKey?
}

/// Maps FreeSky named keys (`KEY_NAMES`) to macOS virtual key codes independent of layout.
public enum SpecialKeyCodes {
    public static func resolve(_ keyName: String) -> ResolvedKey? {
        switch keyName.lowercased() {
        case "mod", "super":
            return ResolvedKey(keyCode: UInt16(kVK_Command), isModifier: true, modifierFlag: .maskCommand)
        case "ctrl":
            return ResolvedKey(keyCode: UInt16(kVK_Control), isModifier: true, modifierFlag: .maskControl)
        case "alt":
            return ResolvedKey(keyCode: UInt16(kVK_Option), isModifier: true, modifierFlag: .maskAlternate)
        case "shift":
            return ResolvedKey(keyCode: UInt16(kVK_Shift), isModifier: true, modifierFlag: .maskShift)
        case "caps_lock":
            return ResolvedKey(keyCode: UInt16(kVK_CapsLock), isModifier: true, modifierFlag: .maskAlphaShift)
        case "enter":
            return ResolvedKey(keyCode: UInt16(kVK_Return))
        case "tab":
            return ResolvedKey(keyCode: UInt16(kVK_Tab))
        case "escape":
            return ResolvedKey(keyCode: UInt16(kVK_Escape))
        case "space":
            return ResolvedKey(keyCode: UInt16(kVK_Space))
        case "backspace":
            return ResolvedKey(keyCode: UInt16(kVK_Delete))
        case "delete":
            return ResolvedKey(keyCode: UInt16(kVK_ForwardDelete))
        case "insert":
            return ResolvedKey(keyCode: UInt16(kVK_Help))
        case "up":
            return ResolvedKey(keyCode: UInt16(kVK_UpArrow))
        case "down":
            return ResolvedKey(keyCode: UInt16(kVK_DownArrow))
        case "left":
            return ResolvedKey(keyCode: UInt16(kVK_LeftArrow))
        case "right":
            return ResolvedKey(keyCode: UInt16(kVK_RightArrow))
        case "home":
            return ResolvedKey(keyCode: UInt16(kVK_Home))
        case "end":
            return ResolvedKey(keyCode: UInt16(kVK_End))
        case "page_up":
            return ResolvedKey(keyCode: UInt16(kVK_PageUp))
        case "page_down":
            return ResolvedKey(keyCode: UInt16(kVK_PageDown))
        case "print_screen":
            return ResolvedKey(keyCode: UInt16(kVK_F13))
        case "menu":
            return ResolvedKey(keyCode: 0x6E)
        case "f1":
            return ResolvedKey(keyCode: UInt16(kVK_F1))
        case "f2":
            return ResolvedKey(keyCode: UInt16(kVK_F2))
        case "f3":
            return ResolvedKey(keyCode: UInt16(kVK_F3))
        case "f4":
            return ResolvedKey(keyCode: UInt16(kVK_F4))
        case "f5":
            return ResolvedKey(keyCode: UInt16(kVK_F5))
        case "f6":
            return ResolvedKey(keyCode: UInt16(kVK_F6))
        case "f7":
            return ResolvedKey(keyCode: UInt16(kVK_F7))
        case "f8":
            return ResolvedKey(keyCode: UInt16(kVK_F8))
        case "f9":
            return ResolvedKey(keyCode: UInt16(kVK_F9))
        case "f10":
            return ResolvedKey(keyCode: UInt16(kVK_F10))
        case "f11":
            return ResolvedKey(keyCode: UInt16(kVK_F11))
        case "f12":
            return ResolvedKey(keyCode: UInt16(kVK_F12))
        default:
            return nil
        }
    }
}

/// Pure character-to-virtual-key table, used both by the cached system layout and by unit tests.
public struct MappedKeyboardLayout: KeyboardLayoutProviding, Sendable {
    private let unshifted: [Character: UInt16]
    private let shifted: [Character: UInt16]

    public init(unshifted: [Character: UInt16], shifted: [Character: UInt16] = [:]) {
        self.unshifted = unshifted
        self.shifted = shifted
    }

    public func resolve(keyName: String) -> ResolvedKey? {
        if let special = SpecialKeyCodes.resolve(keyName) {
            return special
        }
        guard keyName.count == 1, let char = keyName.first else {
            return nil
        }
        if let code = unshifted[char] {
            return ResolvedKey(keyCode: code, needsShift: false)
        }
        if let code = shifted[char] {
            return ResolvedKey(keyCode: code, needsShift: true)
        }
        let lowered = Character(String(char).lowercased())
        if lowered != char, let code = unshifted[lowered] {
            return ResolvedKey(keyCode: code, needsShift: true)
        }
        return nil
    }

    public static let usQWERTY = MappedKeyboardLayout(
        unshifted: [
            "a": UInt16(kVK_ANSI_A), "b": UInt16(kVK_ANSI_B), "c": UInt16(kVK_ANSI_C),
            "d": UInt16(kVK_ANSI_D), "e": UInt16(kVK_ANSI_E), "f": UInt16(kVK_ANSI_F),
            "g": UInt16(kVK_ANSI_G), "h": UInt16(kVK_ANSI_H), "i": UInt16(kVK_ANSI_I),
            "j": UInt16(kVK_ANSI_J), "k": UInt16(kVK_ANSI_K), "l": UInt16(kVK_ANSI_L),
            "m": UInt16(kVK_ANSI_M), "n": UInt16(kVK_ANSI_N), "o": UInt16(kVK_ANSI_O),
            "p": UInt16(kVK_ANSI_P), "q": UInt16(kVK_ANSI_Q), "r": UInt16(kVK_ANSI_R),
            "s": UInt16(kVK_ANSI_S), "t": UInt16(kVK_ANSI_T), "u": UInt16(kVK_ANSI_U),
            "v": UInt16(kVK_ANSI_V), "w": UInt16(kVK_ANSI_W), "x": UInt16(kVK_ANSI_X),
            "y": UInt16(kVK_ANSI_Y), "z": UInt16(kVK_ANSI_Z),
            "0": UInt16(kVK_ANSI_0), "1": UInt16(kVK_ANSI_1), "2": UInt16(kVK_ANSI_2),
            "3": UInt16(kVK_ANSI_3), "4": UInt16(kVK_ANSI_4), "5": UInt16(kVK_ANSI_5),
            "6": UInt16(kVK_ANSI_6), "7": UInt16(kVK_ANSI_7), "8": UInt16(kVK_ANSI_8),
            "9": UInt16(kVK_ANSI_9),
            "-": UInt16(kVK_ANSI_Minus), "=": UInt16(kVK_ANSI_Equal),
            "[": UInt16(kVK_ANSI_LeftBracket), "]": UInt16(kVK_ANSI_RightBracket),
            "\\": UInt16(kVK_ANSI_Backslash), ";": UInt16(kVK_ANSI_Semicolon),
            "'": UInt16(kVK_ANSI_Quote), ",": UInt16(kVK_ANSI_Comma),
            ".": UInt16(kVK_ANSI_Period), "/": UInt16(kVK_ANSI_Slash),
            "`": UInt16(kVK_ANSI_Grave),
        ],
        shifted: [
            "!": UInt16(kVK_ANSI_1), "@": UInt16(kVK_ANSI_2), "#": UInt16(kVK_ANSI_3),
            "$": UInt16(kVK_ANSI_4), "%": UInt16(kVK_ANSI_5), "^": UInt16(kVK_ANSI_6),
            "&": UInt16(kVK_ANSI_7), "*": UInt16(kVK_ANSI_8), "(": UInt16(kVK_ANSI_9),
            ")": UInt16(kVK_ANSI_0), "_": UInt16(kVK_ANSI_Minus), "+": UInt16(kVK_ANSI_Equal),
            "{": UInt16(kVK_ANSI_LeftBracket), "}": UInt16(kVK_ANSI_RightBracket),
            "|": UInt16(kVK_ANSI_Backslash), ":": UInt16(kVK_ANSI_Semicolon),
            "\"": UInt16(kVK_ANSI_Quote), "<": UInt16(kVK_ANSI_Comma),
            ">": UInt16(kVK_ANSI_Period), "?": UInt16(kVK_ANSI_Slash),
            "~": UInt16(kVK_ANSI_Grave),
        ]
    )
}

/// Resolves characters against the user's active macOS keyboard layout using UCKeyTranslate.
/// Caches the layout table on MainActor so `resolve(keyName:)` is safe on the input callback thread.
public final class SystemKeyboardLayoutProvider: KeyboardLayoutProviding, @unchecked Sendable {
    private let lock = NSLock()
    private var cachedLayout: MappedKeyboardLayout = .usQWERTY
    private var observer: NSObjectProtocol?

    public init() {}

    @MainActor
    public func startObserving() {
        refreshOnMainThread()
        guard observer == nil else { return }
        observer = DistributedNotificationCenter.default().addObserver(
            forName: Notification.Name(kTISNotifySelectedKeyboardInputSourceChanged as String),
            object: nil,
            queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated {
                self?.refreshOnMainThread()
            }
        }
    }

    @MainActor
    public func stopObserving() {
        if let observer {
            DistributedNotificationCenter.default().removeObserver(observer)
            self.observer = nil
        }
    }

    @MainActor
    public func refreshOnMainThread() {
        if let built = Self.buildCurrentLayoutTable() {
            lock.withLock {
                cachedLayout = built
            }
        }
    }

    public func resolve(keyName: String) -> ResolvedKey? {
        let layout = lock.withLock { cachedLayout }
        return layout.resolve(keyName: keyName)
    }

    @MainActor
    private static func buildCurrentLayoutTable() -> MappedKeyboardLayout? {
        guard let layoutData = currentUCKeyboardLayoutData() else {
            return nil
        }
        let keyboardType = UInt32(LMGetKbdType())
        var unshifted: [Character: UInt16] = [:]
        var shifted: [Character: UInt16] = [:]

        layoutData.withUnsafeBytes { rawBuffer in
            guard let layoutPtr = rawBuffer.baseAddress?.assumingMemoryBound(to: UCKeyboardLayout.self) else {
                return
            }
            let shiftModifierState = UInt32((shiftKey >> 8) & 0xFF)
            for keyCode in UInt16(0)..<128 {
                if let char = translate(keyCode: keyCode, modifierState: 0, keyboardType: keyboardType, layout: layoutPtr),
                   unshifted[char] == nil {
                    unshifted[char] = keyCode
                }
                if let char = translate(
                    keyCode: keyCode,
                    modifierState: shiftModifierState,
                    keyboardType: keyboardType,
                    layout: layoutPtr
                ), shifted[char] == nil {
                    shifted[char] = keyCode
                }
            }
        }

        return MappedKeyboardLayout(unshifted: unshifted, shifted: shifted)
    }

    @MainActor
    private static func currentUCKeyboardLayoutData() -> Data? {
        if let current = TISCopyCurrentKeyboardLayoutInputSource()?.takeRetainedValue(),
           let data = extractLayoutData(from: current) {
            return data
        }
        if let fallback = TISCopyCurrentASCIICapableKeyboardLayoutInputSource()?.takeRetainedValue(),
           let data = extractLayoutData(from: fallback) {
            return data
        }
        return nil
    }

    @MainActor
    private static func extractLayoutData(from source: TISInputSource) -> Data? {
        guard let rawPtr = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData) else {
            return nil
        }
        let cfData = Unmanaged<CFData>.fromOpaque(rawPtr).takeUnretainedValue()
        return cfData as Data
    }

    private static func translate(
        keyCode: UInt16,
        modifierState: UInt32,
        keyboardType: UInt32,
        layout: UnsafePointer<UCKeyboardLayout>
    ) -> Character? {
        var deadKeyState: UInt32 = 0
        var chars = [UniChar](repeating: 0, count: 4)
        var length = 0
        let status = UCKeyTranslate(
            layout,
            keyCode,
            UInt16(kUCKeyActionDown),
            modifierState,
            keyboardType,
            OptionBits(kUCKeyTranslateNoDeadKeysMask),
            &deadKeyState,
            chars.count,
            &length,
            &chars
        )
        guard status == noErr, length > 0 else { return nil }
        let string = String(utf16CodeUnits: chars, count: length)
        guard string.count == 1, let first = string.first, !first.isWhitespace else {
            return nil
        }
        return first
    }
}
