import AppKit
import CoreGraphics
import ImageIO
import SwiftUI
import UniformTypeIdentifiers
import XCTest
@testable import FreeSkyApp
@testable import FreeSkyKit

/// Renders every major FreeSky interface state to PNG in both Light and Dark modes into
/// `docs/screenshots/macos/`: the bar and what lies on the desktop with SwiftUI's `ImageRenderer`,
/// and everything made of system forms from real windows that never come onto a screen.
@MainActor
final class ScreenshotRenderTests: XCTestCase {
    private var repoRoot: URL {
        // Resolve repository root relative to this test source file.
        let fileURL = URL(fileURLWithPath: #filePath)
        return fileURL
            .deletingLastPathComponent() // FreeSkyAppTests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent() // macos
            .deletingLastPathComponent() // repo root
    }

    private var outputDirectoryOverride: URL?

    private var outputDirectory: URL {
        outputDirectoryOverride ?? repoRoot.appendingPathComponent("docs/screenshots/macos", isDirectory: true)
    }

    func testRenderAllViewsLightAndDark() throws {
        if ProcessInfo.processInfo.environment["FREESKY_SKIP_SCREENSHOTS"] == "1" {
            let tempDir = FileManager.default.temporaryDirectory
                .appendingPathComponent("freesky-shots-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(at: tempDir, withIntermediateDirectories: true)
            outputDirectoryOverride = tempDir
            defer {
                outputDirectoryOverride = nil
                try? FileManager.default.removeItem(at: tempDir)
            }
            // Smoke-check every rendering path in light and dark without writing all ~70 documentation PNGs.
            try renderBar(name: "bar-idle.png") { _ in }
            try renderDesktopText(DesktopText(Self.answers[0].1), name: "answer-fact.png")
            try renderMenuBar()
            try renderOverlay(name: "overlay-light.png", scheme: .light)
            try renderWindow(
                SettingsWindowController.makeWindow(
                    makeSettingsViewModel(section: .general), in: OutsideWindow(), forPicture: true
                ),
                name: "settings-general-dark.png", scheme: .dark
            )
            try renderWindow(
                FirstRunWindowController.makeWindow(
                    makeFirstRunViewModel(isConnected: false), step: .ai, in: OutsideWindow(), forPicture: true
                ) {},
                name: "first-run-ai-light.png", scheme: .light
            )
            try renderSheet(.claude, name: "connect-key-light.png", scheme: .light)
            return
        }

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
                }
                for (name, hearing, state) in [
                    ("bar-hearing.png", Hearing.speech, SessionState.listening),
                    ("bar-understanding.png", .understanding, .listening),
                    ("bar-working-hearing.png", .speech, .executing),
                ] {
                    try renderBar(name: name) {
                        $0.apply(.state(state: state))
                        $0.apply(.capturing(screen: true, microphone: true))
                        $0.apply(.hearing(hearing: hearing))
                        $0.apply(.microphoneLevel(level: 0.34))
                    }
                }
                for (name, isListening, draft) in [
                    ("bar-working.png", true, ""), ("bar-working-muted.png", false, ""),
                    ("bar-correcting.png", true, "No, the other folder"),
                ] {
                    try renderBar(name: name) {
                        $0.apply(.message(id: 1, speaker: .user, text: "Open Finder and sort the downloads by date", done: true))
                        $0.apply(.state(state: .executing))
                        $0.apply(.capturing(screen: true, microphone: isListening))
                        $0.apply(.actionStarted(id: 10, action: .openApp(name: "Finder"), summary: "opening Finder"))
                        $0.draftText = draft
                    }
                }
                try renderBar(name: "bar-paused.png") {
                    $0.apply(.state(state: .executing))
                    $0.apply(.capturing(screen: true, microphone: false))
                    $0.apply(.actionStarted(id: 11, action: .type(text: "INV-204"), summary: "typing in Numbers"))
                    $0.apply(.state(state: .humanControl))
                }
                try renderBar(name: "bar-problem.png") {
                    $0.apply(.problem(
                        message: "OpenAI: the usage limit has been reached.",
                        hint: "It can be used again in 50 minutes. Until then, Google Gemini writes down what you say."
                    ))
                }
                try renderBar(name: "bar-nobody-listens.png") {
                    $0.apply(.configChanged(config: Config()))
                    $0.apply(.onDevice(setup: .absent(bytes: DemoCore.download)))
                    $0.apply(.onDeviceNeeded)
                }
                try renderBar(name: "bar-getting-ready.png") {
                    $0.apply(.configChanged(config: Config(transcriber: .onDevice)))
                    $0.apply(.onDevice(setup: .downloading(done: 113_000_000, bytes: DemoCore.download, waiting: false)))
                    $0.apply(.onDeviceNeeded)
                }
                let question = PendingConfirmation(
                    id: 1,
                    message: "FreeSky wants to click \"Delete\" in Finder.\nThis may delete something for good.\nThe agent says: Remove the 14 old export files",
                    risk: .delete,
                    presentedAt: 0
                )
                for (name, hasKeyboard) in [("bar-asking.png", false), ("bar-asking-keyboard.png", true)] {
                    try renderBar(name: name, question: question, hasKeyboard: hasKeyboard) {
                        $0.apply(.confirmationNeeded(id: 1, message: question.message, risk: question.risk))
                        $0.apply(.state(state: .awaitingConfirmation))
                        $0.apply(.capturing(screen: true, microphone: false))
                    }
                }
                for (name, answer) in Self.answers { try renderDesktopText(DesktopText(answer), name: "answer-\(name).png") }
                try renderDesktopText(
                    DesktopText("**Export** is in the menu File, below Print."), name: "answer-pointing.png",
                    drawing: OverlayItem(id: 1, shape: .highlight(bounds: Rect(x: 1010, y: 640, w: 180, h: 44), label: "Here"))
                )
                try renderBar(name: "bar-question.png") {
                    $0.apply(.state(state: .listening))
                    $0.apply(.capturing(screen: false, microphone: true))
                    $0.apply(.question(text: "There are two files called \"Report\". Do you want the one from today?"))
                }
            }

            if scheme == .light { try renderMenuBar() }

            // 3. Overlay (highlight, arrow, note with close button, agent cursor)
            try renderOverlay(name: "overlay-\(suffix).png", scheme: scheme)

            // 4. Settings, setup and connecting, each in the window it has.
            for section in SettingsSection.allCases {
                let window = SettingsWindowController.makeWindow(
                    makeSettingsViewModel(section: section), in: OutsideWindow(), forPicture: true
                )
                // These are longer than the window, and all of them is worth seeing.
                if let height: CGFloat = [.general: 1262, .privacy: 780, .diagnostics: 1519][section] {
                    window.setContentSize(CGSize(width: SettingsView.size.width, height: height))
                }
                try renderWindow(window, name: "settings-\(section.rawValue)-\(suffix).png", scheme: scheme)
            }
            for (name, updater) in [
                ("ready", makeUpdater(.ready("0.1.2"))), ("failed", makeUpdater(.failed(.unreachable))),
                ("ahead", makeUpdater(.nothingNew, version: "0.1.2-nightly.20261230.1")),
                ("move", makeUpdater(place: .passing)),
            ] {
                let window = SettingsWindowController.makeWindow(
                    makeSettingsViewModel(section: .general, updater: updater), in: OutsideWindow(), forPicture: true
                )
                try renderWindow(window, name: "settings-update-\(name)-\(suffix).png", scheme: scheme)
            }
            for (name, setup) in [
                ("downloading", OnDeviceSetup.downloading(done: 85_000_000, bytes: DemoCore.download, waiting: false)),
                ("ready", .ready(bytes: DemoCore.download)),
                ("no-room", .failed(why: .noRoom, needed: 400_000_000, bytes: DemoCore.download)),
            ] {
                let vm = makeSettingsViewModel(section: .ai)
                var config = vm.config
                config.transcriber = .onDevice
                vm.apply(.configChanged(config: config))
                vm.apply(.onDevice(setup: setup))
                let window = SettingsWindowController.makeWindow(vm, in: OutsideWindow(), forPicture: true)
                try renderWindow(window, name: "settings-ai-\(name)-\(suffix).png", scheme: scheme)
            }
            let locked = makeSettingsViewModel(section: .safety)
            locked.apply(.state(state: .executing))
            try renderWindow(
                SettingsWindowController.makeWindow(locked, in: OutsideWindow(), forPicture: true),
                name: "settings-safety-locked-\(suffix).png", scheme: scheme
            )
            for (step, name) in [
                (FirstRunStep.ai, "ai"), (.ai, "chatgpt"), (.permissions, "permissions"), (.done, "done"), (.done, "missing"),
            ] {
                let vm = makeFirstRunViewModel(isConnected: ["chatgpt", "done"].contains(name))
                if name == "done" { vm.apply(.permission(permission: .accessibility, status: .granted)) }
                let window = FirstRunWindowController.makeWindow(vm, step: step, in: OutsideWindow(), forPicture: true) {}
                try renderWindow(window, name: "first-run-\(name)-\(suffix).png", scheme: scheme)
            }
            for (name, isAllowed) in [("permission-guide", false), ("permission-guide-allowed", true)] {
                let vm = makeFirstRunViewModel(isConnected: true)
                vm.apply(.permission(permission: .screenCapture, status: isAllowed ? .granted : .denied))
                let icon = repoRoot.appendingPathComponent("assets/icon-1024.png")
                try renderFloatingCard(
                    PermissionGuideView(
                        viewModel: vm, permission: .screenCapture, app: URL(fileURLWithPath: "/Applications/FreeSky.app"),
                        icon: try XCTUnwrap(NSImage(contentsOf: icon)), onBack: {}, onClose: {}
                    ),
                    name: "\(name)-\(suffix).png", scheme: scheme
                )
            }
            try renderStates(name: "states-\(suffix).png", scheme: scheme)
            try renderSheet(.claude, name: "connect-key-\(suffix).png", scheme: scheme)
            try renderSheet(.server, name: "connect-failed-\(suffix).png", scheme: scheme) {
                $0.apply(.connecting(step: .failed(
                    message: "Nothing answers at this address.",
                    hint: "Check the address, that the server is running, and that this computer is in its network."
                )))
            }
            try renderSheet(.chatGPT, name: "connect-browser-\(suffix).png", scheme: scheme) {
                $0.apply(.connecting(step: .browser(url: "https://auth.example")))
            }
            try renderSheet(.chatGPT, name: "connect-done-\(suffix).png", scheme: scheme) {
                $0.apply(.onDevice(setup: .absent(bytes: DemoCore.download)))
                $0.apply(.connecting(step: .done(provider: "chatgpt")))
            }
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
        name: String, question: PendingConfirmation? = nil, hasKeyboard: Bool = false, _ prepare: (AppViewModel) -> Void
    ) throws {
        let vm = AppViewModel(core: DemoCore(stepDelayNanoseconds: 0))
        prepare(vm)
        // As the two windows lie on the screen.
        let isLow = vm.isTaskRunning
        let picture = VStack(spacing: -8) {
            FloatingPanelView(viewModel: vm)
                .overlay(alignment: .top) {
                    if vm.bar.mode == .working {
                        WorkingMotion(animation: vm.config.general.workingAnimation)
                            .offset(y: FloatingPanelView.margin + WorkingWindow.overlap - WorkingMotion.side)
                    }
                }
                .padding(.top, isLow ? WorkingWindow.room : 0)
            if let question {
                ConfirmationCardView(
                    confirmation: question, isInteractive: true, isListening: vm.capturingMicrophone,
                    choice: hasKeyboard ? .dontAllow : nil, shortcut: "⌥Space",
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

    /// One of each kind. The question decides which it is.
    private static let answers = [
        ("fact", "21 °C, and dry until Sunday"),
        ("reason", """
        The train is late because **a signal has failed** near Piacenza, and trains can use only one of the two tracks there.

        The railway expects it to be repaired by **18:30**. Until then, trains to Bologna leave up to 40 minutes later than planned.
        """),
        ("list", """
        Le notizie principali di oggi:
        - **Neve al Nord**, diverse strade chiuse e treni in ritardo
        - **Elezioni**, i primi risultati attesi in serata
        - **Milano**, apre il nuovo museo, gratis per una settimana
        """),
        ("table", """
        What the two plans have:
        | | Free | Team |
        |---|---|---|
        | **Price** | 0 € | 12 € a month |
        | **Projects** | 3 | As many as you like |
        | **Support** | Forum | By email, within a day |
        """),
        ("code", "This shows what takes up the most room:\n```\ndu -h -d 1 ~ | sort -h | tail\n```"),
    ]

    /// On a white page full of black text, which is the hardest thing to write over.
    private func renderDesktopText(_ content: DesktopText, name: String, drawing: OverlayItem? = nil) throws {
        let screen = NSRect(x: 0, y: 0, width: 1440, height: 900)
        let (writing, size) = DesktopTextController.fitted(content, in: screen.size)
        let place = DesktopTextController.place(in: screen, besides: .topCentre, drawings: drawing != nil)
        let frame = drawing == nil ? screen : DesktopTextController.frame(size, in: screen, besides: .topCentre)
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
            if let drawing {
                OverlayView(displayBounds: Rect(x: 0, y: 0, w: screen.width, h: screen.height), items: [drawing])
            }
            DesktopTextView(writing: writing, place: place) {}
                .frame(width: frame.width, height: frame.height)
                .offset(x: frame.minX, y: screen.height - frame.maxY)
            // As it lies above it on the screen.
            FloatingPanelView(viewModel: AppViewModel(core: SilentCore()))
                .frame(height: FloatingPanelView.pillHeight + 2 * FloatingPanelView.margin)
                .frame(maxWidth: .infinity)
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

    private func renderSheet(
        _ service: AIService, name: String, scheme: ColorScheme, _ prepare: (AppViewModel) -> Void = { _ in }
    ) throws {
        let vm = AppViewModel(core: SilentCore())
        var request = ConnectRequest(service)
        if service == .server { request.address = "my-server:8080" }
        let sheet = NSHostingView(
            rootView: ConnectSheet(viewModel: vm, request: request).environment(\.isStaticPreviewRender, true)
        )
        let window = OutsideWindow()
        window.styleMask = .borderless
        window.isReleasedWhenClosed = false
        window.contentView = sheet
        try renderWindow(window, name: name, scheme: scheme) {
            prepare(vm)
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            window.setContentSize(sheet.fittingSize)
        }
    }

    /// What is only there for a moment: under the pointer, while keys are recorded, and when something is wrong.
    private func renderStates(name: String, scheme: ColorScheme) throws {
        let vm = makeSettingsViewModel(section: .general)
        vm.hotKeyWarning = "⌃Space is used by another application."
        let window = OutsideWindow()
        window.styleMask = [.titled, .fullSizeContentView]
        window.isReleasedWhenClosed = false
        window.contentView = NSHostingView(rootView: VStack(spacing: 0) {
            Form {
                Section("Under the pointer") {
                    AnimationPicker(choice: .constant(.cloud))
                    LabeledContent("Remove") {
                        Button {} label: { Image(systemName: "minus.circle.fill").frame(width: 24, height: 24) }
                            .buttonStyle(.round).foregroundStyle(.explanation)
                    }
                }
                Section("Wrong") {
                    Trouble("⌃Space is used by another application.")
                    RowLabel("Listening", "There is not enough room on this Mac. Free 400 MB, then try again.", isTrouble: true)
                }
            }.formStyle(.grouped).frame(height: 400)
            List {
                RowButton {} label: { Label("1Password", systemImage: "app.fill") }
                RowButton {} label: { Label("Bitwarden", systemImage: "app.fill") }
                RowButton {} label: { Label("KeePassXC", systemImage: "app.fill") }
            }.listStyle(.inset).frame(height: 120)
        }.frame(width: 620))
        try renderWindow(window, name: name, scheme: scheme) {
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            window.setContentSize(window.contentView?.fittingSize ?? .zero)
            RunLoop.main.run(until: Date().addingTimeInterval(0.2))
            // Every second one, so that both can be seen.
            for (place, area) in all(PointerArea.Area.self, in: window.contentView).enumerated() where place % 2 == 1 { area.report(true) }
        }
    }

    /// The icon as usual, with a new version ready, and the same with its menu open: large, and as large as it is.
    private func renderMenuBar() throws {
        func icons(_ scheme: ColorScheme, enlarged: CGFloat) -> some View {
            let ink = scheme == .dark ? Color.white : .black
            return HStack(spacing: 14 * enlarged) {
                ForEach(0..<3) { place in
                    Image(nsImage: StatusBarController.icon(hasDot: place > 0))
                        .resizable()
                        .frame(width: 19 * enlarged, height: 19 * enlarged)
                        .foregroundStyle(ink.opacity(0.9))
                        .frame(width: 31 * enlarged, height: 24 * enlarged)
                        .background(ink.opacity(place == 2 ? 0.16 : 0), in: Capsule(style: .circular))
                }
            }
        }
        let both = HStack(spacing: 0) {
            ForEach([ColorScheme.light, .dark], id: \.self) { scheme in
                VStack(spacing: 20) {
                    icons(scheme, enlarged: 5)
                    icons(scheme, enlarged: 1)
                }
                .padding(24)
                .background(scheme == .dark ? Color(white: 0.15) : Color(white: 0.93))
            }
        }
        try renderDirect(both, name: "menu-bar-update.png", scheme: .light)
    }

    /// As it is on the screen, though outside of it. Glass is missing, which only the window server
    /// draws: buttons have the style from before it, and the sidebar lies on the plain window.
    private func renderWindow(
        _ window: NSWindow, name: String, scheme: ColorScheme, _ prepare: () -> Void = {}
    ) throws {
        let appearance = try XCTUnwrap(NSAppearance(named: scheme == .dark ? .darkAqua : .aqua))
        window.appearance = appearance
        // Should a window ever get onto a screen after all, there is still nothing to see.
        window.alphaValue = 0
        window.ignoresMouseEvents = true
        window.setFrameOrigin(NSPoint(x: -6000, y: -6000))
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        prepare()
        RunLoop.main.run(until: Date().addingTimeInterval(0.35))
        XCTAssertFalse(NSScreen.screens.contains { $0.frame.intersects(window.frame) }, name)
        XCTAssertFalse(NSApp.isActive, name)

        let view = try XCTUnwrap(window.contentView?.superview)
        let sidebar = sidebarList(in: view)
        if let sidebar {
            // The chosen row is of glass too while something else has the keyboard.
            window.makeFirstResponder(sidebar)
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
        }
        let picture = try bitmap(view.bounds.size)
        view.cacheDisplay(in: view.bounds, to: picture)
        let context = try XCTUnwrap(NSGraphicsContext(bitmapImageRep: picture))
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        NSGraphicsContext.current = context
        if let sidebar {
            let list = try bitmap(sidebar.bounds.size)
            sidebar.cacheDisplay(in: sidebar.bounds, to: list)
            if scheme == .dark { lightenText(of: list, except: sidebar.rect(ofRow: sidebar.selectedRow)) }
            list.draw(in: sidebar.convert(sidebar.bounds, to: view))
        }
        if scheme == .dark {
            for field in all(NSSearchField.self, in: view) { try drawSearch(field, in: view) }
        }
        appearance.performAsCurrentDrawingAppearance {
            NSColor.windowBackgroundColor.setFill()
            view.bounds.fill(using: .destinationOver)
        }
        context.flushGraphics()
        XCTAssertGreaterThan(picture.pixelsWide, 600, name)
        let data = try XCTUnwrap(picture.representation(using: .png, properties: [:]))
        try data.write(to: outputDirectory.appendingPathComponent(name))
    }

    /// Sharp on every Mac, whatever screen it has.
    private func bitmap(_ size: NSSize) throws -> NSBitmapImageRep {
        let picture = try XCTUnwrap(NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: Int(size.width * 2), pixelsHigh: Int(size.height * 2),
            bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
            colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
        ))
        picture.size = size
        return picture
    }

    /// Text on dark glass is drawn in black, and the window server makes it light. The chosen row is not of
    /// glass, and black there is meant to be black.
    private func lightenText(of picture: NSBitmapImageRep, except chosen: NSRect) {
        guard let data = picture.bitmapData else { return }
        let rows = Int(chosen.minY * 2)..<Int(chosen.maxY * 2)
        for y in 0..<picture.pixelsHigh where !rows.contains(y) {
            for x in 0..<picture.pixelsWide {
                let pixel = data + y * picture.bytesPerRow + x * 4
                if pixel[3] > 0, pixel[0] == 0, pixel[1] == 0, pixel[2] == 0 {
                    // The colours are multiplied by the opacity.
                    for part in 0..<3 { pixel[part] = UInt8(Int(pixel[3]) * 9 / 10) }
                }
            }
        }
    }

    /// A search field is of glass itself. Without the window server only its shape is there, which is white,
    /// as is the text on it.
    private func drawSearch(_ field: NSSearchField, in view: NSView) throws {
        let place = field.convert(field.bounds, to: view)
        NSColor.clear.setFill()
        place.fill(using: .copy)
        NSColor(white: 1, alpha: 0.1).setFill()
        NSBezierPath(roundedRect: place, xRadius: place.height / 2, yRadius: place.height / 2).fill()
        // The first part is the shape, with the sign on it. The others are the text.
        for part in all(NSButton.self, in: field) as [NSView] + field.subviews.dropFirst() {
            let drawn = try bitmap(part.bounds.size)
            part.cacheDisplay(in: part.bounds, to: drawn)
            drawn.draw(
                in: part.convert(part.bounds, to: view), from: .zero, operation: .sourceOver, fraction: 1,
                respectFlipped: true, hints: nil
            )
        }
    }

    /// What lies on glass is left out with it, but can be drawn by itself.
    private func sidebarList(in view: NSView) -> NSTableView? {
        if let list = view as? NSTableView { return list }
        return view.subviews.lazy.compactMap { self.sidebarList(in: $0) }.first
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

    /// As in the application that people download.
    private func makeUpdater(
        _ event: UpdateEvent = .nothingNew, version: String = "0.1.0", place: UpdatePlace = .good
    ) -> Updater {
        let file = NSTemporaryDirectory() + "freesky-tests-\(UUID().uuidString)", engine = SilentUpdateEngine()
        defer { try? FileManager.default.removeItem(atPath: file + ".plist") }
        let updater = Updater(
            version: version, engine: place == .good ? engine : nil, place: place,
            memory: UpdateMemory(UserDefaults(suiteName: file)!), now: { Date() - 2 * 60 * 60 }
        )
        engine.onEvent?(event)
        return updater
    }

    private func makeSettingsViewModel(section: SettingsSection, updater: Updater? = nil) -> AppViewModel {
        let updater = updater ?? makeUpdater()
        let config = Config(
            general: General(
                shortcut: "ctrl+space",
                stopShortcut: "ctrl+alt+escape",
                muteShortcut: "alt+shift+space",
                customInstructions: "Prefer keyboard shortcuts over menu clicks when possible. Use ISO dates (YYYY-MM-DD).",
                launchAtLogin: false,
                onboarded: true
            ),
            control: Control(actionSpeed: .balanced, modelSpeed: .default, keepFocus: false, resumeAfterSecs: 3, maxTurns: 100),
            voice: Voice(listenOnOpen: false, repliesAloud: false, voice: "alloy"),
            privacy: Privacy(),
            memory: Memory(enabled: true),
            safety: Safety(),
            agent: ModelRef(provider: "my-server", model: "claude-sonnet-5-6"),
            live: ModelRef(provider: "my-server", model: "gpt-realtime-2.1"),
            transcriber: ModelRef(provider: "my-server", model: "gemini-3-flash"),
            providers: [
                Provider(id: "my-server", style: .auto, baseUrl: "https://my-server.example.org/v1"),
                Provider(id: "chatgpt", style: .openai, baseUrl: "https://api.openai.com/v1", account: .chatgpt),
                Provider(id: "ollama", style: .openaiChat, baseUrl: "http://localhost:11434/v1", keyless: true),
            ]
        )
        let vm = AppViewModel(core: SilentCore(), loginItem: FakeLoginItem(), updater: updater)
        vm.apply(.configChanged(config: config))
        for provider in config.providers { vm.apply(.keyStatus(provider: provider.id, present: true)) }
        vm.apply(.models(provider: "my-server", models: DemoCore.models, error: nil))
        vm.apply(.models(provider: "chatgpt", models: [DemoCore.models[1]], error: nil))
        vm.apply(.models(provider: "ollama", models: [], error: "Ollama is not running on this computer."))
        vm.apply(.providerTested(provider: "my-server", model: "claude-sonnet-5-6", error: nil, latencyMs: 1420))
        vm.apply(.memory(entries: [
            MemoryEntry(id: 1, text: "Uses the Helium profile Work for everything about clients", learned: true),
            MemoryEntry(id: 2, text: "Name for forms: Ada Lovelace, 12 St James's Square, London SW1Y 4JH, United Kingdom. Company: Analytical Engines"),
            MemoryEntry(id: 3, text: "Wants dates written as 28/12/2026", learned: true),
        ]))
        vm.apply(.permission(permission: .microphone, status: .granted))
        vm.apply(.permission(permission: .screenCapture, status: .granted))
        vm.apply(.permission(permission: .accessibility, status: .denied))
        vm.selectedSettingsSection = section
        // The picture of the Lab page shows what it offers on a Mac that can do it.
        if section == .lab {
            var capabilities = Capabilities.currentMacOS()
            capabilities.insideApps = true
            vm.apply(.capabilities(capabilities: capabilities))
        }
        if section == .diagnostics { vm.apply(.diagnostics(report: makeReport())) }
        return vm
    }

    /// An hour with one task in it, during which the window server had to work as well.
    private func makeReport() -> Diagnostics {
        let task: [(Float, Float)] = [
            (0.09, 0.14), (0.31, 0.38), (0.44, 0.52), (0.38, 0.47), (0.52, 0.63), (0.41, 0.55), (0.47, 0.58), (0.22, 0.31), (0.05, 0.12),
        ]
        let minutes = (0..<60).map { place in
            guard (24..<33).contains(place) else {
                // Never quite the same, but the same in every picture.
                let wave = Float(place * 7 % 11) / 11
                return Minute(freesky: 0.002 + 0.003 * wave, windowServer: 0.02 + 0.035 * Float(place * 5 % 13) / 13)
            }
            return Minute(freesky: task[place - 24].0, windowServer: task[place - 24].1)
        }
        let own = minutes.compactMap(\.freesky)
        return Diagnostics(
            processes: [
                ProcessUse(who: .freesky, now: 0.003, average: own.reduce(0, +) / 60, peak: own.max(), memory: 280_000_000),
                ProcessUse(who: .windowServer, now: 0.041, memory: 1_290_000_000),
                ProcessUse(who: .audioServer, now: 0.012, memory: 61_000_000),
                ProcessUse(who: .screenCapture, now: 0, memory: 38_000_000),
                ProcessUse(who: .accessibility, now: 0.001, memory: 19_000_000),
            ],
            minutes: minutes,
            timings: [
                Timing(what: .task, count: 6, failed: 1, averageMs: 74_300, longestMs: 192_000),
                Timing(what: .look, count: 131, averageMs: 640, longestMs: 2900),
                Timing(what: .model, count: 128, failed: 2, averageMs: 3400, longestMs: 19_400),
                Timing(what: .action, count: 117, averageMs: 380, longestMs: 1700),
                Timing(what: .microphoneStart, count: 1, averageMs: 270, longestMs: 270),
                Timing(what: .transcription, count: 9, averageMs: 1200, longestMs: 2600),
            ],
            incidents: [Incident(kind: .busyWhileIdle, lastAction: .drag, count: 3, minutesAgo: 5)]
        )
    }

    private func makeFirstRunViewModel(isConnected: Bool) -> AppViewModel {
        let vm = AppViewModel(core: SilentCore())
        vm.apply(.onDevice(setup: .absent(bytes: DemoCore.download)))
        if isConnected {
            var config = vm.config
            config.providers = [Provider(id: "chatgpt", style: .openai, baseUrl: "https://api.openai.com/v1", account: .chatgpt)]
            config.agent = ModelRef(provider: "chatgpt", model: DemoCore.models[1].id)
            vm.apply(.configChanged(config: config))
        }
        vm.apply(.permission(permission: .screenCapture, status: .granted))
        vm.apply(.permission(permission: .accessibility, status: .notDetermined))
        vm.apply(.permission(permission: .microphone, status: .notDetermined))
        return vm
    }
}

/// Stays outside of every screen, where AppKit would bring a window with a title bar back, and never
/// takes the keyboard. It says that it has it, because controls are grey otherwise.
class OutsideWindow: NSWindow {
    override func constrainFrameRect(_ frame: NSRect, to screen: NSScreen?) -> NSRect { frame }
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
    override var isKeyWindow: Bool { true }
    override var isMainWindow: Bool { true }
}

@MainActor
private final class SilentUpdateEngine: UpdateEngine {
    var onEvent: ((UpdateEvent) -> Void)?
    func check(_ channel: UpdateChannel, gets: Bool) {}
    func letGo() {}
    func holdsEnd(until end: @escaping () -> Void) -> Bool { false }
    func install() {}
}

/// Answers nothing, so that a picture shows what the test has put there.
private final class SilentCore: FreeSkyCore, @unchecked Sendable {
    let events = AsyncStream<Event> { $0.finish() }
    func send(_ command: Command) -> Bool { true }
    func emergencyStop() {}
    func pushFrame(_ frame: CapturedFrame) {}
    func pushAudio(_ samples: [Int16]) {}
    func reportHumanActivity(_ activity: HumanActivity) {}
    func shutdown() {}
}
