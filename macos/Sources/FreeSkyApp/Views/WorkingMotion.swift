import AppKit
import FreeSkyKit
import SwiftUI

/// One of the animations for a working agent, above the bar or in the settings.
struct WorkingMotion: View {
    /// As wide and high as it is shown.
    static let side: CGFloat = 64

    let animation: WorkingAnimation

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.isStaticPreviewRender) private var isStaticPreviewRender

    var body: some View {
        Group {
            if isStaticPreviewRender {
                if let still = MotionSheet.still(of: animation) { Image(decorative: still, scale: 2) }
            } else {
                LiveMotion(animation: animation, moves: !reduceMotion)
            }
        }
        .frame(width: Self.side, height: Self.side)
        .accessibilityHidden(true)
    }
}

private struct LiveMotion: NSViewRepresentable {
    let animation: WorkingAnimation
    let moves: Bool

    func makeNSView(context: Context) -> MotionView {
        MotionView(animation: animation, moves: moves)
    }

    func updateNSView(_ view: MotionView, context: Context) {
        view.show(animation, moves: moves)
    }
}

/// The pictures of one animation, drawn once for everybody who shows it, and forgotten with the last of them.
@MainActor
final class MotionSheet {
    /// Drawn for screens with small dots, whatever this one has.
    static let pixels = Int(WorkingMotion.side) * 2

    private struct Drawn: @unchecked Sendable {
        let image: CGImage?
    }

    private struct Known {
        weak var sheet: MotionSheet?
    }

    private static var known: [WorkingAnimation: Known] = [:]

    private var image: CGImage?
    private var waiting: [(CGImage) -> Void] = []

    static func of(_ animation: WorkingAnimation) -> MotionSheet {
        if let sheet = known[animation]?.sheet { return sheet }
        let sheet = MotionSheet()
        known[animation] = Known(sheet: sheet)
        let size = pixels
        Task { [weak sheet] in
            let drawn = await Task.detached(priority: .userInitiated) {
                Drawn(image: MotionPictures.sheet(animation, size: size))
            }.value
            guard let sheet, let image = drawn.image else { return }
            sheet.image = image
            sheet.waiting.forEach { $0(image) }
            sheet.waiting = []
        }
        return sheet
    }

    func whenDrawn(_ use: @escaping (CGImage) -> Void) {
        if let image { use(image) } else { waiting.append(use) }
    }

    /// One picture, for a test that makes pictures itself.
    static func still(of animation: WorkingAnimation) -> CGImage? {
        MotionPictures.sheet(animation, size: pixels)?
            .cropping(to: CGRect(x: 0, y: 0, width: pixels, height: pixels))
    }
}

/// Shows the sheet through a window as large as one picture. Core Animation pushes it on outside of this
/// process, so that it costs nothing here however long the agent works.
final class MotionView: NSView {
    private let sheetLayer = CALayer()
    private var animation: WorkingAnimation
    private var moves: Bool
    private var sheet: MotionSheet

    init(animation: WorkingAnimation, moves: Bool) {
        self.animation = animation
        self.moves = moves
        sheet = .of(animation)
        super.init(frame: CGRect(x: 0, y: 0, width: WorkingMotion.side, height: WorkingMotion.side))
        wantsLayer = true
        layer?.masksToBounds = true
        sheetLayer.anchorPoint = .zero
        sheetLayer.bounds = CGRect(
            x: 0, y: 0, width: CGFloat(MotionPictures.columns) * WorkingMotion.side,
            height: CGFloat(MotionPictures.rows) * WorkingMotion.side
        )
        layer?.addSublayer(sheetLayer)
        load()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not used")
    }

    func show(_ animation: WorkingAnimation, moves: Bool) {
        guard animation != self.animation || moves != self.moves else { return }
        self.moves = moves
        if animation != self.animation {
            self.animation = animation
            sheet = .of(animation)
        }
        load()
    }

    /// Where the sheet has to lie for this picture. The first is in its upper left corner.
    static func place(of frame: Int) -> CGPoint {
        let (column, row) = (frame % MotionPictures.columns, frame / MotionPictures.columns)
        return CGPoint(
            x: -CGFloat(column) * WorkingMotion.side,
            y: -CGFloat(MotionPictures.rows - 1 - row) * WorkingMotion.side
        )
    }

    /// Clicks are for what lies around it.
    override func hitTest(_ point: NSPoint) -> NSView? {
        nil
    }

    private func load() {
        let expected = sheet
        expected.whenDrawn { [weak self, weak expected] image in
            guard let self, self.sheet === expected else { return }
            self.play(image)
        }
    }

    private func play(_ image: CGImage) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        sheetLayer.contents = image
        sheetLayer.position = Self.place(of: 0)
        CATransaction.commit()
        sheetLayer.removeAnimation(forKey: "motion")
        guard moves else { return }
        let count = MotionPictures.columns * MotionPictures.rows
        let motion = CAKeyframeAnimation(keyPath: "position")
        motion.values = (0..<count).map { NSValue(point: Self.place(of: $0)) }
        motion.calculationMode = .discrete
        motion.duration = Double(count) / MotionPictures.framesPerSecond
        motion.repeatCount = .infinity
        motion.isRemovedOnCompletion = false
        sheetLayer.add(motion, forKey: "motion")
    }
}
