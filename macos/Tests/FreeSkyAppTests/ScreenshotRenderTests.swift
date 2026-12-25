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

            // 1. Floating panel states
            try renderFloatingCard(
                FloatingPanelView(viewModel: makeIdlePanelViewModel()),
                name: "panel-idle-\(suffix).png",
                scheme: scheme
            )
            try renderFloatingCard(
                FloatingPanelView(viewModel: makeListeningPanelViewModel()),
                name: "panel-listening-\(suffix).png",
                scheme: scheme
            )
            try renderFloatingCard(
                FloatingPanelView(viewModel: makeExecutingPanelViewModel()),
                name: "panel-executing-\(suffix).png",
                scheme: scheme
            )
            try renderFloatingCard(
                FloatingPanelView(viewModel: makeHumanControlPanelViewModel()),
                name: "panel-human-control-\(suffix).png",
                scheme: scheme
            )
            try renderFloatingCard(
                FloatingPanelView(viewModel: makeAwaitingConfirmationPanelViewModel()),
                name: "panel-awaiting-confirmation-\(suffix).png",
                scheme: scheme
            )
            try renderFloatingCard(
                FloatingPanelView(viewModel: makeRefusedPanelViewModel()),
                name: "panel-refused-\(suffix).png",
                scheme: scheme
            )

            // 2. Confirmation card (multi-line core format: what / why it matters / what the agent says)
            let confirmation = PendingConfirmation(
                id: 1,
                message: "Click button \"Delete\" in Finder\nThis deletes files or data.\nThe agent says: Remove the 14 old export files as asked.",
                risk: .delete,
                presentedAt: 0
            )
            try renderFloatingCard(
                ConfirmationCardView(
                    confirmation: confirmation,
                    isInteractive: true,
                    onDontAllow: {},
                    onAllowOnce: {}
                ),
                name: "confirmation-card-\(suffix).png",
                scheme: scheme
            )

            // It looks the same in light and dark.
            if scheme == .light {
                try renderDesktopText(DesktopText(kind: .answer, text: """
                Le notizie principali di oggi:
                - **Neve al Nord**, diverse strade chiuse e treni in ritardo
                - **Elezioni**, i primi risultati attesi in serata
                - **Milano**, apre il nuovo museo, gratis per una settimana

                Fonte: ansa.it, pagina iniziale
                """), name: "desktop-text-answer.png")
                try renderDesktopText(
                    DesktopText(kind: .question, text: "There are two files called \"Report\". Do you want the one from today?"),
                    name: "desktop-text-question.png"
                )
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

    /// On a white page full of black text, which is the hardest thing to write over.
    private func renderDesktopText(_ content: DesktopText, name: String) throws {
        let screen = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let (view, size) = DesktopTextController.fitted(content, in: screen.size)
        let frame = DesktopTextController.frame(size, for: content.kind, in: screen, besides: .topRight)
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

    private func makeIdlePanelViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.state(state: .idle))
        return vm
    }

    private func makeListeningPanelViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.state(state: .listening))
        vm.apply(.capturing(screen: true, microphone: true))
        vm.apply(.microphoneLevel(level: 0.65))
        vm.draftText = "Export the Q4 budget table as PDF"
        return vm
    }

    private func makeExecutingPanelViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.message(id: 1, speaker: .user, text: "Check system update status", done: true))
        vm.apply(.message(id: 2, speaker: .agent, text: "macOS is up to date.", done: true))
        vm.apply(.message(id: 3, speaker: .user, text: "Open Finder and sort Downloads by date.", done: true))
        vm.apply(.message(id: 4, speaker: .agent, text: "Switching to the Downloads folder and sorting by date modified.", done: true))
        vm.apply(.state(state: .executing))
        vm.apply(.capturing(screen: true, microphone: false))
        vm.apply(.actionStarted(id: 10, action: .openApp(name: "Finder"), summary: "opening Finder"))
        return vm
    }

    private func makeHumanControlPanelViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.message(id: 1, speaker: .user, text: "Fill out the invoice number in Numbers.", done: true))
        vm.apply(.actionStarted(id: 11, action: .type(text: "INV-204"), summary: "typing in Numbers"))
        vm.noteLocalHumanActivity(.pointer)
        vm.apply(.state(state: .humanControl))
        vm.resumeCountdownSecs = 3
        return vm
    }

    private func makeAwaitingConfirmationPanelViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.message(id: 1, speaker: .user, text: "Send the summary email to Alex.", done: true))
        vm.apply(.message(id: 2, speaker: .agent, text: "Draft is ready in Mail.", done: true))
        vm.apply(.actionStarted(id: 12, action: .click(at: Point(x: 100, y: 100), count: 1), summary: "clicking Send"))
        vm.apply(.state(state: .awaitingConfirmation))
        return vm
    }

    private func makeRefusedPanelViewModel() -> AppViewModel {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        vm.apply(.message(id: 1, speaker: .user, text: "Delete the 14 old export files in Finder.", done: true))
        vm.apply(.actionFinished(id: 13, outcome: .refused(message: "You did not allow this step.")))
        vm.apply(.state(state: .listening))
        return vm
    }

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
            voice: Voice(listenOnOpen: false, speakReplies: true, voice: "alloy"),
            privacy: Privacy(),
            safety: Safety(),
            agent: ModelRef(provider: "anthropic", model: "claude-sonnet-5-6"),
            live: ModelRef(provider: "openai", model: "gpt-realtime-2.1"),
            transcriber: nil,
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
