// Draws AppIcon.icns, the icon in Finder and Spotlight. Run in macos/ after a change here:
//   swift draw-app-icon.swift
// The shape is the "active" menu bar icon of MenuBarStatus.swift.
import AppKit

let lines: [[(x: CGFloat, y: CGFloat)]] = [
    [(8, 1.5), (8, 4.5)],
    [(8, 11.5), (8, 14.5)],
    [(1.5, 8), (13.5, 8)],
    [(10, 4.5), (13.5, 8), (10, 11.5)],
]

/// Apple's grid: a tile of 824 in a square of 1024.
func png(pixels: Int) -> Data {
    let bitmap = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
        samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
        bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bitmap)
    let toPixels = NSAffineTransform()
    toPixels.scale(by: CGFloat(pixels) / 1024)
    toPixels.concat()

    let tile = NSBezierPath(
        roundedRect: NSRect(x: 100, y: 100, width: 824, height: 824), xRadius: 185, yRadius: 185)
    NSGradient(
        starting: NSColor(srgbRed: 0.05, green: 0.32, blue: 0.80, alpha: 1),
        ending: NSColor(srgbRed: 0.22, green: 0.62, blue: 0.98, alpha: 1))!.draw(
            in: tile, angle: 90)

    // The shape spans x 1.5 to 13.5, so its middle is 7.5, not 8.
    let scale: CGFloat = 36
    NSColor.white.setStroke()
    for line in lines {
        let path = NSBezierPath()
        path.lineWidth = 1.7 * scale
        path.lineCapStyle = .round
        path.lineJoinStyle = .round
        for (index, point) in line.enumerated() {
            let place = NSPoint(x: 512 + (point.x - 7.5) * scale, y: 512 - (point.y - 8) * scale)
            if index == 0 { path.move(to: place) } else { path.line(to: place) }
        }
        path.stroke()
    }
    return bitmap.representation(using: .png, properties: [:])!
}

let folder = URL(fileURLWithPath: "target/AppIcon.iconset")
try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
for size in [16, 32, 128, 256, 512] {
    try png(pixels: size).write(to: folder.appendingPathComponent("icon_\(size)x\(size).png"))
    try png(pixels: size * 2)
        .write(to: folder.appendingPathComponent("icon_\(size)x\(size)@2x.png"))
}
let pack = Process()
pack.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
pack.arguments = ["-c", "icns", "-o", "AppIcon.icns", folder.path]
try pack.run()
pack.waitUntilExit()
exit(pack.terminationStatus)
