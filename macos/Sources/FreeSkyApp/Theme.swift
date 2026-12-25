import SwiftUI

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

    public var windowBackground: Color {
        if isDark {
            return isHighContrast ? Color(white: 0.08) : Color(white: 0.13)
        } else {
            return isHighContrast ? Color.white : Color(white: 0.965)
        }
    }

    public var sidebarBackground: Color {
        if isDark {
            return isHighContrast ? Color(white: 0.05) : Color(white: 0.105)
        } else {
            return isHighContrast ? Color(white: 0.94) : Color(white: 0.935)
        }
    }

    public var panelSurface: Color {
        if isDark {
            return isHighContrast ? Color(white: 0.09) : Color(white: 0.15)
        } else {
            return isHighContrast ? Color.white : Color(white: 0.985)
        }
    }

    public var cardSurface: Color {
        if isDark {
            return isHighContrast ? Color(white: 0.13) : Color(white: 0.185)
        } else {
            return Color.white
        }
    }

    public var inputSurface: Color {
        if isDark {
            return isHighContrast ? Color(white: 0.06) : Color(white: 0.115)
        } else {
            return Color.white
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

    public var separator: Color {
        if isDark {
            return Color.white.opacity(isHighContrast ? 0.30 : 0.11)
        } else {
            return Color.black.opacity(isHighContrast ? 0.25 : 0.09)
        }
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

    public var success: Color {
        isDark ? Color(red: 0.25, green: 0.82, blue: 0.45) : Color(red: 0.10, green: 0.56, blue: 0.26)
    }

    public var warning: Color {
        isDark ? Color(red: 0.98, green: 0.72, blue: 0.22) : Color(red: 0.74, green: 0.44, blue: 0.02)
    }

    public var danger: Color {
        isDark ? Color(red: 0.98, green: 0.38, blue: 0.35) : Color(red: 0.78, green: 0.14, blue: 0.14)
    }
}

/// Uses a real `ScrollView` in live AppKit windows, and renders content directly during
/// off-screen `ImageRenderer` snapshots (where AppKit-backed `NSScrollView` renders blank).
struct AdaptiveScrollView<Content: View>: View {
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @ViewBuilder let content: () -> Content

    var body: some View {
        if isStaticPreviewRender {
            VStack(alignment: .leading, spacing: 0) {
                content()
                Spacer(minLength: 0)
            }
            .frame(maxWidth: .infinity, alignment: .topLeading)
        } else {
            ScrollView {
                content()
            }
        }
    }
}

/// Native `TextField` live; identically styled SwiftUI box during off-screen `ImageRenderer` snapshots.
struct AdaptiveTextField: View {
    let placeholder: String
    @Binding var text: String
    var monospaced: Bool = false
    var isDisabled: Bool = false
    var onSubmit: (() -> Void)? = nil

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        let effectivelyDisabled = isDisabled || !isEnabled
        if isStaticPreviewRender {
            HStack(spacing: 0) {
                Text(text.isEmpty ? placeholder : text)
                    .font(monospaced ? .system(size: 12.5, design: .monospaced) : .system(size: 13))
                    .foregroundStyle(text.isEmpty ? palette.secondaryText : palette.primaryText)
                    .lineLimit(1)
                    .truncationMode(.tail)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(palette.inputSurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(palette.border, lineWidth: palette.borderWidth)
            )
            .opacity(effectivelyDisabled ? 0.55 : 1.0)
        } else {
            TextField(placeholder, text: $text)
                .textFieldStyle(.roundedBorder)
                .font(monospaced ? .system(size: 12.5, design: .monospaced) : .system(size: 13))
                .disabled(isDisabled)
                .onSubmit { onSubmit?() }
        }
    }
}

/// Native `SecureField` live; identically styled SwiftUI box during off-screen `ImageRenderer` snapshots.
struct AdaptiveSecureField: View {
    let placeholder: String
    @Binding var text: String

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        if isStaticPreviewRender {
            HStack(spacing: 0) {
                let shown = text.isEmpty ? placeholder : String(repeating: "•", count: min(16, text.count))
                Text(shown)
                    .font(.system(size: 13))
                    .foregroundStyle(text.isEmpty ? palette.secondaryText : palette.primaryText)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(height: 24)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(palette.inputSurface)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(palette.border, lineWidth: palette.borderWidth)
            )
            .opacity(isEnabled ? 1.0 : 0.55)
        } else {
            SecureField(placeholder, text: $text)
                .textFieldStyle(.roundedBorder)
        }
    }
}

/// Crisp segmented control rendered identically in live AppKit windows and `ImageRenderer` snapshots.
struct AdaptiveSegmentedControl<Option: Hashable>: View {
    let options: [(Option, String)]
    @Binding var selection: Option
    let accessibilityLabel: String
    /// Each segment is as wide as its label needs, instead of all of them being equal.
    var fitsLabels = false

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        HStack(spacing: 2) {
            ForEach(Array(options.enumerated()), id: \.offset) { _, pair in
                let isSelected = selection == pair.0
                let selectedFill = isEnabled
                    ? Color.accentColor
                    : palette.secondaryText.opacity(colorScheme == .dark ? 0.32 : 0.22)
                let labelColor: Color = {
                    if isEnabled {
                        return isSelected ? Color.white : palette.primaryText
                    }
                    return isSelected ? palette.primaryText.opacity(0.65) : palette.secondaryText.opacity(0.75)
                }()
                Button {
                    selection = pair.0
                } label: {
                    // Always takes the room of the selected label, so that a choice moves nothing.
                    Text(pair.1)
                        .font(.system(size: 12, weight: .semibold))
                        .hidden()
                        .overlay {
                            Text(pair.1)
                                .font(.system(size: 12, weight: isSelected ? .semibold : .regular))
                                .foregroundStyle(labelColor)
                        }
                        .lineLimit(1)
                        .padding(.horizontal, 10)
                        .frame(maxWidth: fitsLabels ? nil : .infinity, minHeight: 22)
                        .background(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(isSelected ? selectedFill : Color.clear)
                        )
                }
                .buttonStyle(.plain)
                .accessibilityLabel("\(accessibilityLabel): \(pair.1)")
                .accessibilityAddTraits(isSelected ? .isSelected : [])
            }
        }
        .padding(2)
        .background(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .fill(palette.subtleFill)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 7, style: .continuous)
                .strokeBorder(palette.border, lineWidth: palette.borderWidth)
        )
    }
}

/// Crisp numeric stepper rendered identically live and in `ImageRenderer` snapshots.
struct AdaptiveStepper: View {
    @Binding var value: Int
    let range: ClosedRange<Int>
    let step: Int
    let accessibilityLabel: String
    /// Each segment is as wide as its label needs, instead of all of them being equal.
    var fitsLabels = false

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.colorSchemeContrast) private var contrast
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        let palette = SurfacePalette(colorScheme: colorScheme, contrast: contrast)
        HStack(spacing: 6) {
            Text("\(value)")
                .font(.system(size: 13, weight: .medium))
                .monospacedDigit()
                .foregroundStyle(palette.primaryText)
                .frame(minWidth: 34, alignment: .trailing)

            HStack(spacing: 0) {
                Button {
                    value = max(range.lowerBound, value - step)
                } label: {
                    Image(systemName: "minus")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(value <= range.lowerBound ? palette.secondaryText : palette.primaryText)
                        .frame(width: 24, height: 22)
                }
                .buttonStyle(.plain)
                .disabled(value <= range.lowerBound)
                .accessibilityLabel("Decrease \(accessibilityLabel)")

                Rectangle()
                    .fill(palette.separator)
                    .frame(width: 1, height: 14)

                Button {
                    value = min(range.upperBound, value + step)
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(value >= range.upperBound ? palette.secondaryText : palette.primaryText)
                        .frame(width: 24, height: 22)
                }
                .buttonStyle(.plain)
                .disabled(value >= range.upperBound)
                .accessibilityLabel("Increase \(accessibilityLabel)")
            }
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(palette.subtleFill)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(palette.border, lineWidth: palette.borderWidth)
            )
        }
        .opacity(isEnabled ? 1.0 : 0.55)
    }
}
