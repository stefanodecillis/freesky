import AppKit
import CoreGraphics
import ImageIO
import SwiftUI
import UniformTypeIdentifiers
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// Renders every major FreeSky interface state to PNG off-screen using SwiftUI's `ImageRenderer`
/// (no window, no app launch) in both Light and Dark modes into `docs/screenshots/macos/`.
@MainActor
final class ScreenshotRenderTests: XCTestCase {
    private var outputDirectory: URL {
        // Resolve repository root relative to this test source file.
        let fileURL = URL(fileURLWithPath: #filePath)
        let repoRoot = fileURL
            .deletingLastPathComponent() // FreeSkyAppTests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent() // macos
            .deletingLastPathComponent() // repo root
        return repoRoot.appendingPathComponent("docs/screenshots/macos", isDirectory: true)
    }

    func testRenderAllViewsLightAndDark() throws {
        try FileManager.default.createDirectory(at: outputDirectory, withIntermediateDirectories: true)

        for scheme in [ColorScheme.light, ColorScheme.dark] {
            let suffix = scheme == .light ? "light" : "dark"

            // The bar and the writing look the same in light and dark.
            if scheme == .light {
                try renderBar(name: "bar-idle.png") { _ in }
                try renderBar(name: "bar-typed.png") { $0.draftText = "Open the calendar" }
                try renderBar(name: "bar-listening.png") {
                    $0.apply(.state(state: .listening))
                    $0.apply(.capturing(screen: true, microphone: true))
                    $0.apply(.microphoneLevel(level: 0.5))
                }
                try renderBar(name: "bar-working.png") {
                    $0.apply(.message(id: 1, speaker: .user, text: "Open Finder and sort the downloads by date", done: true))
                    $0.apply(.state(state: .executing))
                    $0.apply(.capturing(screen: true, microphone: false))
                    $0.apply(.actionStarted(id: 10, action: .openApp(name: "Finder"), summary: "opening Finder"))
                }
                try renderBar(name: "bar-paused.png") {
                    $0.apply(.state(state: .executing))
                    $0.apply(.capturing(screen: true, microphone: false))
                    $0.apply(.actionStarted(id: 11, action: .type(text: "INV-204"), summary: "typing in Numbers"))
                    $0.noteLocalHumanActivity(.pointer)
                    $0.apply(.state(state: .humanControl))
                }
                try renderBar(name: "bar-problem.png") {
                    $0.apply(.problem(
                        message: "openai: the usage limit has been reached.",
                        hint: "It can be used again in 50 minutes. Until then, gemini writes down what you say."
                    ))
                }
                try renderBar(
                    name: "bar-asking.png",
                    question: PendingConfirmation(
                        id: 1,
                        message: "FreeSky wants to click \"Delete\" in Finder.\nThis may delete something for good.\nThe agent says: Remove the 14 old export files",
                        risk: .delete,
                        presentedAt: 0
                    )
                ) {
                    $0.apply(.state(state: .awaitingConfirmation))
                    $0.apply(.capturing(screen: true, microphone: false))
                }
                try renderDesktopText(DesktopText("""
                Le notizie principali di oggi:
                - **Neve al Nord**, diverse strade chiuse e treni in ritardo
                - **Elezioni**, i primi risultati attesi in serata
                - **Milano**, apre il nuovo museo, gratis per una settimana
                """), name: "desktop-text-answer.png")
                try renderBar(name: "bar-question.png") {
                    $0.apply(.state(state: .listening))
                    $0.apply(.capturing(screen: false, microphone: true))
                    $0.apply(.question(text: "There are two files called \"Report\". Do you want the one from today?"))
                }
            }

            // 3. Overlay (highlight, arrow, note with close button, agent cursor)
            try renderOverlay(name: "overlay-\(suffix).png", scheme: scheme)

            // 4. Each Settings page (plus locked state while executing)
            for section in SettingsSection.allCases {
                let vm = makeSettingsViewModel(section: section)
                try renderDirect(
                    SettingsView(viewModel: vm),
                    name: "settings-\(section.rawValue)-\(suffix).png",
                    scheme: scheme
                )
            }
            let lockedSafetyVM = makeSettingsViewModel(section: .safety)
            lockedSafetyVM.apply(.state(state: .executing))
            try renderDirect(
                SettingsView(viewModel: lockedSafetyVM),
                name: "settings-safety-locked-\(suffix).png",
                scheme: scheme
            )

            // 5. First run steps
            try renderDirect(
                FirstRunView(viewModel: makeFirstRunViewModel(), initialStep: .model),
                name: "first-run-model-\(suffix).png",
                scheme: scheme
            )
            try renderDirect(
                FirstRunView(viewModel: makeFirstRunViewModel(), initialStep: .permissions),
                name: "first-run-permissions-\(suffix).png",
                scheme: scheme
            )
            try renderDirect(
                FirstRunView(viewModel: makeFirstRunViewModel(), initialStep: .firstTask),
                name: "first-run-task-\(suffix).png",
                scheme: scheme
            )
        }
    }

    // MARK: - Rendering Helpers

    private func renderFloatingCard<V: View>(_ content: V, name: String, scheme: ColorScheme) throws {
        let backdropColor = scheme == .dark ? Color(red: 0.08, green: 0.09, blue: 0.11) : Color(red: 0.89, green: 0.91, blue: 0.94)
        let framed = content
            .padding(24)
            .background(backdropColor)
        try renderDirect(framed, name: name, scheme: scheme)
    }

    /// At the top of a white page, where it has to stand out most.
    private func renderBar(
        name: String, question: PendingConfirmation? = nil, _ prepare: (AppViewModel) -> Void
    ) throws {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        prepare(vm)
        let picture = VStack(spacing: -8) {
            FloatingPanelView(viewModel: vm)
            if let question {
                ConfirmationCardView(
                    confirmation: question, isInteractive: true, isListening: vm.capturingMicrophone,
                    onDontAllow: {}, onAllowOnce: {}
                )
            }
        }
        .padding(.bottom, 16)
        .frame(width: 400)
        .background(alignment: .top) {
            Text(String(repeating: "Some black text on a white page. ", count: 12))
                .font(.system(size: 15)).foregroundStyle(Color.black).padding(12)
        }
        .background(Color.white)
        .clipped()
        try renderDirect(picture, name: name, scheme: .light)
    }

    /// On a white page full of black text, which is the hardest thing to write over.
    private func renderDesktopText(_ content: DesktopText, name: String) throws {
        let screen = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let (view, size) = DesktopTextController.fitted(content, in: screen.size)
        let frame = DesktopTextController.frame(size, in: screen, besides: .topRight)
        let page = HStack(alignment: .top, spacing: 30) {
            ForEach(0..<3, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(0..<6, id: \.self) { _ in
                        Text("Headline of the day").font(.system(size: 30, weight: .bold, design: .serif))
                        LinearGradient(colors: [.yellow, .red, .teal], startPoint: .leading, endPoint: .trailing)
                            .frame(height: 70)
                        Text(String(repeating: "Some black text on a white page. ", count: 6)).font(.system(size: 15))
                    }
                }
            }
        }
        .foregroundStyle(Color.black)
        .padding(30)
        let desktop = ZStack(alignment: .topLeading) {
            Color.white
            page.frame(width: screen.width, height: screen.height, alignment: .top).clipped()
            view.frame(width: size.width, height: size.height)
                .offset(x: frame.minX, y: screen.height - frame.maxY)
        }
        .frame(width: screen.width, height: screen.height)
        .clipped()
        try renderDirect(desktop, name: name, scheme: .light)
    }

    private func renderOverlay(name: String, scheme: ColorScheme) throws {
        let displayBounds = Rect(x: 0, y: 0, w: 920, h: 540)
        let items: [OverlayItem] = [
            OverlayItem(
                id: 1,
                shape: .highlight(bounds: Rect(x: 84, y: 120, w: 230, h: 48), label: "Export button")
            ),
            OverlayItem(
                id: 2,
                shape: .arrow(from: Point(x: 332, y: 144), to: Point(x: 492, y: 230), label: "Next step")
            ),
            OverlayItem(
                id: 3,
                shape: .note(
                    at: Point(x: 560, y: 110),
                    text: "Waiting for export sheet to open before saving to Documents."
                )
            ),
        ]

        // Neutral mock desktop backdrop behind the transparent overlay so highlights, arrows,
        // notes, and the second pointer are clearly visible for inspection.
        let mockDesktop = ZStack(alignment: .topLeading) {
            LinearGradient(
                colors: scheme == .dark
                    ? [Color(red: 0.10, green: 0.12, blue: 0.16), Color(red: 0.07, green: 0.08, blue: 0.11)]
                    : [Color(red: 0.88, green: 0.92, blue: 0.96), Color(red: 0.82, green: 0.86, blue: 0.91)],
                startPoint: .topLeading,
                endPoint: .bottomTrailing
            )

            // Mock app window behind overlay.
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(scheme == .dark ? Color(white: 0.16) : Color.white)
                .overlay(
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(Color.primary.opacity(0.12), lineWidth: 1)
                )
                .frame(width: 720, height: 390)
                .offset(x: 52, y: 68)

            OverlayView(
                displayBounds: displayBounds,
                items: items
            )

            AgentCursorView(model: AgentCursorModel())
                .offset(x: 500 - AgentCursorView.tip.x, y: 238 - AgentCursorView.tip.y)
        }
        .frame(width: 920, height: 540)

        try renderDirect(mockDesktop, name: name, scheme: scheme)
    }

    private func renderDirect<V: View>(_ content: V, name: String, scheme: ColorScheme) throws {
        let prepared = content
            .environment(\.colorScheme, scheme)
            .environment(\.isStaticPreviewRender, true)

        let appearanceName: NSAppearance.Name = scheme == .dark ? .darkAqua : .aqua
        var renderedImage: CGImage?
        if let appearance = NSAppearance(named: appearanceName) {
            appearance.performAsCurrentDrawingAppearance {
                let renderer = ImageRenderer(content: prepared)
                renderer.scale = 2.0
                renderedImage = renderer.cgImage
            }
        } else {
            let renderer = ImageRenderer(content: prepared)
            renderer.scale = 2.0
            renderedImage = renderer.cgImage
        }

        let cgImage = try XCTUnwrap(renderedImage, "ImageRenderer returned nil for \(name)")
        XCTAssertGreaterThan(cgImage.width, 100, "Unexpectedly narrow image for \(name)")
        XCTAssertGreaterThan(cgImage.height, 60, "Unexpectedly short image for \(name)")

        let destinationURL = outputDirectory.appendingPathComponent(name)
        guard let destination = CGImageDestinationCreateWithURL(
            destinationURL as CFURL,
            UTType.png.identifier as CFString,
            1,
            nil
        ) else {
            XCTFail("Could not create PNG destination for \(name)")
            return
        }
        CGImageDestinationAddImage(destination, cgImage, nil)
        XCTAssertTrue(CGImageDestinationFinalize(destination), "Could not write PNG for \(name)")
    }

    // MARK: - Fixtures

    private func makeSettingsViewModel(section: SettingsSection) -> AppViewModel {
        let config = Config(
            general: General(
                shortcut: "ctrl+space",
                stopShortcut: "ctrl+alt+escape",
                customInstructions: "Prefer keyboard shortcuts over menu clicks when possible. Use ISO dates (YYYY-MM-DD).",
                launchAtLogin: false,
                onboarded: true
            ),
            control: Control(actionSpeed: .balanced, modelSpeed: .default, keepFocus: false, resumeAfterSecs: 3, maxTurns: 100),
            voice: Voice(listenOnOpen: false, repliesAloud: false, voice: "alloy"),
            privacy: Privacy(),
            safety: Safety(),
            agent: ModelRef(provider: "anthropic", model: "claude-sonnet-5-6"),
            live: ModelRef(provider: "openai", model: "gpt-realtime-2.1"),
            transcriber: ModelRef(provider: "openai", model: "gpt-4o-mini-transcribe"),
            providers: [
                Provider(id: "anthropic", style: .anthropic, baseUrl: "https://api.anthropic.com/v1"),
                Provider(id: "openai", style: .openai, baseUrl: "https://api.openai.com/v1"),
                Provider(id: "ollama", style: .openaiChat, baseUrl: "http://localhost:11434/v1", keyless: true),
            ]
        )
        let vm = AppViewModel(core: DemoCore(initialConfig: config, stepDelayNanoseconds: 0), loginItem: FakeLoginItem())
        vm.apply(.configChanged(config: config))
        vm.apply(.keyStatus(provider: "anthropic", present: true))
        vm.apply(.keyStatus(provider: "openai", present: false))
        vm.apply(.providerTested(provider: "anthropic", model: "claude-sonnet-5-6", error: nil, latencyMs: 142))
        vm.apply(.permission(permission: .microphone, status: .granted))
        vm.selectedSettingsSection = section
        return vm
    }

    private func makeFirstRunViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.permission(permission: .screenCapture, status: .granted))
        vm.apply(.permission(permission: .accessibility, status: .notDetermined))
        vm.apply(.permission(permission: .microphone, status: .notDetermined))
        vm.apply(.providerTested(provider: "anthropic", model: "claude-haiku-5-5", error: nil, latencyMs: 128))
        return vm
    }
}
