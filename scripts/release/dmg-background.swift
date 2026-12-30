// Draws what is behind the icons in the window of the disk image: dmg-background.swift OUT.png SCALE
// Light, as Finder writes the names in black over a picture, whatever the appearance of the Mac.
import AppKit

let size = CGSize(width: 600, height: 400)
let scale = CGFloat(Double(CommandLine.arguments[2])!)
let space = CGColorSpace(name: CGColorSpace.sRGB)!
let context = CGContext(
    data: nil, width: Int(size.width * scale), height: Int(size.height * scale), bitsPerComponent: 8, bytesPerRow: 0,
    space: space, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
)!
context.scaleBy(x: scale, y: scale)

func color(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        colorSpace: space,
        components: [16, 8, 0].map { CGFloat(hex >> UInt32($0) & 0xFF) / 255 } + [alpha]
    )!
}

// The sky, lightest where the icons are.
let sky = CGGradient(colorsSpace: space, colors: [color(0xE4E4FF), color(0xF3F1FF), color(0xFFFFFF)] as CFArray, locations: [0, 0.55, 1])!
context.drawLinearGradient(sky, start: CGPoint(x: 0, y: size.height), end: .zero, options: [])

// From the application to the folder.
context.setStrokeColor(color(0x5B45F0, 0.85))
context.setLineWidth(5)
context.setLineCap(.round)
context.setLineJoin(.round)
let middle = CGPoint(x: 300, y: size.height - 190)
context.move(to: CGPoint(x: middle.x - 34, y: middle.y))
context.addLine(to: CGPoint(x: middle.x + 34, y: middle.y))
context.move(to: CGPoint(x: middle.x + 18, y: middle.y + 16))
context.addLine(to: CGPoint(x: middle.x + 34, y: middle.y))
context.addLine(to: CGPoint(x: middle.x + 18, y: middle.y - 16))
context.strokePath()

let picture = NSBitmapImageRep(cgImage: context.makeImage()!)
// So that both pictures are of the same size for whoever shows them.
picture.size = size
try picture.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: CommandLine.arguments[1]))
