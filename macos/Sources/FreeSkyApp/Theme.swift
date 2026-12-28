import SwiftUI

extension ShapeStyle where Self == Color {
    /// For what explains a setting. macOS's own secondary colour has too little contrast on light forms for
    /// small text: 3.9 to 1, and 4.5 is the least that is easy to read.
    static var explanation: Color { Color(nsColor: .labelColor).opacity(0.74) }

    /// The one that `onAccent` is made for. SwiftUI's own is blue in a picture, whatever the owner has chosen.
    static var ownersAccent: Color { Color(nsColor: .controlAccentColor) }

    /// For text on the owner's accent colour. White cannot be read on yellow or orange.
    static var onAccent: Color {
        guard let accent = NSColor.controlAccentColor.usingColorSpace(.sRGB) else { return .white }
        let linear = { (part: CGFloat) in part <= 0.04045 ? part / 12.92 : pow((part + 0.055) / 1.055, 2.4) }
        let light = 0.2126 * linear(accent.redComponent) + 0.7152 * linear(accent.greenComponent) + 0.0722 * linear(accent.blueComponent)
        return 1.05 / (light + 0.05) >= 3 ? .white : .black
    }
}

private struct StaticPreviewRenderKey: EnvironmentKey {
    static let defaultValue: Bool = false
}

public extension EnvironmentValues {
    /// True only during off-screen `ImageRenderer` snapshots so AppKit-backed editors
    /// render a pixel-matched SwiftUI representation instead of an NSView placeholder.
    var isStaticPreviewRender: Bool {
        get { self[StaticPreviewRenderKey.self] }
        set { self[StaticPreviewRenderKey.self] = newValue }
    }
}

/// Semantic surface colours that resolve cleanly in both live AppKit windows and off-screen
/// `ImageRenderer` snapshots, honouring Light/Dark mode and Increase Contrast.
public struct SurfacePalette: Sendable {
    public let colorScheme: ColorScheme
    public let contrast: ColorSchemeContrast

    public init(colorScheme: ColorScheme, contrast: ColorSchemeContrast) {
        self.colorScheme = colorScheme
        self.contrast = contrast
    }

    private var isDark: Bool { colorScheme == .dark }
    private var isHighContrast: Bool { contrast == .increased }

    public var panelSurface: Color {
        if isDark {
            return isHighContrast ? Color(white: 0.09) : Color(white: 0.15)
        } else {
            return isHighContrast ? Color.white : Color(white: 0.985)
        }
    }

    public var subtleFill: Color {
        if isDark {
            return Color.white.opacity(isHighContrast ? 0.14 : 0.07)
        } else {
            return Color.black.opacity(isHighContrast ? 0.09 : 0.045)
        }
    }

    public var border: Color {
        if isDark {
            return Color.white.opacity(isHighContrast ? 0.42 : 0.14)
        } else {
            return Color.black.opacity(isHighContrast ? 0.36 : 0.12)
        }
    }

    public var borderWidth: CGFloat {
        isHighContrast ? 1.5 : 1.0
    }

    public var primaryText: Color {
        isDark ? Color(white: 0.96) : Color(white: 0.10)
    }

    public var secondaryText: Color {
        if isDark {
            return Color(white: isHighContrast ? 0.80 : 0.67)
        } else {
            return Color(white: isHighContrast ? 0.28 : 0.40)
        }
    }

}
