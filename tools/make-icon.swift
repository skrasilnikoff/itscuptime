// Draws Resources/AppIcon.icns. Run from the project root: swift tools/make-icon.swift
// A cup and saucer, like the menu bar icon.
import AppKit

func rgb(_ hex: Int) -> NSColor {
    NSColor(srgbRed: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255,
            blue: CGFloat(hex & 255) / 255, alpha: 1)
}

/// All coordinates are on a 1024×1024 canvas.
func draw() {
    let tile = NSBezierPath(roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 186, yRadius: 186)
    NSGradient(starting: rgb(0x1F2A52), ending: rgb(0x3B4C8C))!.draw(in: tile, angle: 90)

    let cream = rgb(0xFFF8EC), orange = rgb(0xFF9F43)

    // handle (drawn before the cup so that the joint is hidden)
    let handle = NSBezierPath(ovalIn: NSRect(x: 610, y: 384, width: 172, height: 172))
    handle.lineWidth = 48
    cream.setStroke(); handle.stroke()

    // cup
    let cup = NSBezierPath()
    cup.move(to: NSPoint(x: 278, y: 588))
    cup.line(to: NSPoint(x: 698, y: 588))
    cup.curve(to: NSPoint(x: 488, y: 312), controlPoint1: NSPoint(x: 698, y: 420), controlPoint2: NSPoint(x: 612, y: 312))
    cup.curve(to: NSPoint(x: 278, y: 588), controlPoint1: NSPoint(x: 364, y: 312), controlPoint2: NSPoint(x: 278, y: 420))
    cup.close()
    cream.setFill(); cup.fill()

    // saucer
    NSBezierPath(roundedRect: NSRect(x: 226, y: 236, width: 572, height: 48), xRadius: 24, yRadius: 24).fill()

    // steam
    orange.setStroke()
    for x: CGFloat in [392, 488, 584] {
        let steam = NSBezierPath()
        steam.lineWidth = 36; steam.lineCapStyle = .round
        steam.move(to: NSPoint(x: x, y: 646))
        steam.curve(to: NSPoint(x: x, y: 718), controlPoint1: NSPoint(x: x - 40, y: 672), controlPoint2: NSPoint(x: x - 24, y: 692))
        steam.curve(to: NSPoint(x: x, y: 790), controlPoint1: NSPoint(x: x + 24, y: 744), controlPoint2: NSPoint(x: x + 40, y: 764))
        steam.stroke()
    }
}

let fm = FileManager.default
let set = fm.temporaryDirectory.appendingPathComponent("AppIcon.iconset")
try? fm.removeItem(at: set)
try fm.createDirectory(at: set, withIntermediateDirectories: true)
try fm.createDirectory(atPath: "Resources", withIntermediateDirectories: true)
for pt in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let px = pt * scale
        let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8,
                                   samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                                   colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
        let t = NSAffineTransform(); t.scale(by: CGFloat(px) / 1024); t.concat()
        draw()
        NSGraphicsContext.current?.flushGraphics()
        let name = "icon_\(pt)x\(pt)\(scale == 2 ? "@2x" : "").png"
        try rep.representation(using: .png, properties: [:])!.write(to: set.appendingPathComponent(name))
    }
}
let p = try Process.run(URL(fileURLWithPath: "/usr/bin/iconutil"),
                        arguments: ["-c", "icns", set.path, "-o", "Resources/AppIcon.icns"])
p.waitUntilExit()
exit(p.terminationStatus)
