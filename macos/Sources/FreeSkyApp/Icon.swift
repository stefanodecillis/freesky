import AppKit
import SwiftUI

/// The icons drawn for FreeSky, and the marks of the services it can be connected to. See `assets/icons`.
enum Icon: String, CaseIterable, Sendable {
    case mark
    case ai, general, tasks, voice, memory, safety, privacy, instructions, diagnostics, lab
    case server, computer
    case claude, gemini, openai, openrouter, ollama, lmstudio

    /// White, with less where something matters less.
    private var drawing: String {
        switch self {
        case .mark: IconArt.mark
        case .ai: IconArt.ai
        case .general: IconArt.general
        case .tasks: IconArt.tasks
        case .voice: IconArt.voice
        case .memory: IconArt.memory
        case .safety: IconArt.safety
        case .privacy: IconArt.privacy
        case .instructions: IconArt.instructions
        case .diagnostics: IconArt.diagnostics
        case .lab: IconArt.lab
        case .server: IconArt.server
        case .computer: IconArt.computer
        case .claude: IconArt.claude
        case .gemini: IconArt.gemini
        case .openai: IconArt.openai
        case .openrouter: IconArt.openrouter
        case .ollama: IconArt.ollama
        case .lmstudio: IconArt.lmstudio
        }
    }

    /// Its colours belong to it.
    var isColourful: Bool { self == .gemini }

    /// Takes on the colour of the text around it, unless it has its own.
    @MainActor
    func image(size: CGFloat = 24) -> NSImage {
        let key = "\(rawValue) \(size)"
        if let known = Self.drawn[key] { return known }
        let image = NSImage(data: Data(drawing.utf8)) ?? NSImage()
        image.size = NSSize(width: size, height: size)
        image.isTemplate = !isColourful
        Self.drawn[key] = image
        return image
    }

    @MainActor private static var drawn: [String: NSImage] = [:]
}

/// An icon on a coloured tile.
struct IconTile: View {
    struct Look: Equatable, Sendable {
        let icon: Icon
        let top: Color
        let bottom: Color
        var ink = Color.white
    }

    let look: Look
    let size: CGFloat

    @Environment(\.colorScheme) private var colorScheme

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: size * 0.25, style: .continuous)
        // Small ones need more of the room to be read.
        let inner = (size * (size < 26 ? 0.72 : 0.62)).rounded()
        Image(nsImage: look.icon.image(size: inner))
            .renderingMode(look.icon.isColourful ? .original : .template)
            .foregroundStyle(look.ink)
            .frame(width: size, height: size)
            .background(LinearGradient(colors: [look.top, look.bottom], startPoint: .top, endPoint: .bottom), in: shape)
            // Black tiles on black and white ones on white would have no edge.
            .overlay(shape.strokeBorder(colorScheme == .dark ? Color.white.opacity(0.16) : .black.opacity(0.10), lineWidth: 0.5))
            .accessibilityHidden(true)
    }
}

extension Color {
    /// 0xRRGGBB
    init(hex: UInt32) {
        self.init(
            red: Double(hex >> 16 & 0xFF) / 255, green: Double(hex >> 8 & 0xFF) / 255, blue: Double(hex & 0xFF) / 255
        )
    }
}
