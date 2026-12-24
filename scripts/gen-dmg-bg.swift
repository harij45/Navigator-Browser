#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

// Usage: swift gen-dmg-bg.swift <out_1x.png> <out_2x.png>
guard CommandLine.arguments.count >= 3 else {
    fputs("Usage: gen-dmg-bg.swift <out_1x.png> <out_2x.png>\n", stderr)
    exit(1)
}

let out1x = CommandLine.arguments[1]
let out2x = CommandLine.arguments[2]

let logicalWidth: CGFloat = 660
let logicalHeight: CGFloat = 420

func color(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat, _ a: CGFloat = 1.0) -> CGColor {
    CGColor(colorSpace: CGColorSpaceCreateDeviceRGB(), components: [r / 255.0, g / 255.0, b / 255.0, a])!
}

func render(scale: CGFloat, to path: String) {
    let pxW = Int(logicalWidth * scale)
    let pxH = Int(logicalHeight * scale)

    guard let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pxW,
        pixelsHigh: pxH,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    ) else {
        fputs("Failed to create bitmap rep\n", stderr)
        exit(1)
    }
    rep.size = NSSize(width: logicalWidth, height: logicalHeight)

    NSGraphicsContext.saveGraphicsState()
    guard let nsCtx = NSGraphicsContext(bitmapImageRep: rep) else {
        fputs("Failed to create graphics context\n", stderr)
        exit(1)
    }
    NSGraphicsContext.current = nsCtx
    let ctx = nsCtx.cgContext
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.setAllowsFontSmoothing(true)
    ctx.setShouldSmoothFonts(true)

    // Flip coordinate system so y=0 is top (matches Finder coordinates)
    ctx.translateBy(x: 0, y: logicalHeight)
    ctx.scaleBy(x: 1, y: -1)

    // 1. Clean soft cool-mist studio gradient (high contrast for Finder's black labels & dark app icon)
    let bgColors = [
        color(246, 248, 252, 1.0),
        color(237, 240, 247, 1.0),
        color(227, 232, 242, 1.0),
    ] as CFArray
    if let bgGrad = CGGradient(
        colorsSpace: CGColorSpaceCreateDeviceRGB(),
        colors: bgColors,
        locations: [0.0, 0.55, 1.0]
    ) {
        ctx.drawLinearGradient(
            bgGrad,
            start: CGPoint(x: logicalWidth / 2, y: 0),
            end: CGPoint(x: logicalWidth / 2, y: logicalHeight),
            options: []
        )
    }

    // 2. Soft studio lighting blooms (no boxes/borders)
    func drawGlow(center: CGPoint, radius: CGFloat, inner: CGColor, outer: CGColor) {
        if let g = CGGradient(
            colorsSpace: CGColorSpaceCreateDeviceRGB(),
            colors: [inner, outer] as CFArray,
            locations: [0.0, 1.0]
        ) {
            ctx.drawRadialGradient(
                g,
                startCenter: center,
                startRadius: 0,
                endCenter: center,
                endRadius: radius,
                options: [.drawsAfterEndLocation]
            )
        }
    }

    // Luminous top highlight
    drawGlow(
        center: CGPoint(x: logicalWidth * 0.5, y: 20),
        radius: 360,
        inner: color(255, 255, 255, 0.75),
        outer: color(255, 255, 255, 0.0)
    )
    // Gentle cool studio halo behind left icon
    drawGlow(
        center: CGPoint(x: 180, y: 218),
        radius: 150,
        inner: color(140, 162, 224, 0.14),
        outer: color(140, 162, 224, 0.0)
    )
    // Gentle cool blue halo behind Applications folder
    drawGlow(
        center: CGPoint(x: 480, y: 218),
        radius: 150,
        inner: color(76, 158, 255, 0.12),
        outer: color(76, 158, 255, 0.0)
    )

    // 3. Subtle micro-dot grid for refined depth
    ctx.setFillColor(color(15, 22, 42, 0.045))
    let spacing: CGFloat = 22
    var gx: CGFloat = 11
    while gx < logicalWidth {
        var gy: CGFloat = 11
        while gy < logicalHeight {
            ctx.fillEllipse(in: CGRect(x: gx - 0.75, y: gy - 0.75, width: 1.5, height: 1.5))
            gy += spacing
        }
        gx += spacing
    }

    // 4. Sleek center drag-to-install arrow pill (centered between x=180 and x=480)
    let arrowY: CGFloat = 214
    let arrowStartX: CGFloat = 306
    let arrowEndX: CGFloat = 354

    let pillRect = CGRect(x: 294, y: arrowY - 22, width: 72, height: 44)
    let pillPath = CGPath(roundedRect: pillRect, cornerWidth: 22, cornerHeight: 22, transform: nil)
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -2), blur: 10, color: color(15, 22, 45, 0.08))
    ctx.addPath(pillPath)
    ctx.setFillColor(color(255, 255, 255, 0.78))
    ctx.fillPath()
    ctx.restoreGState()

    ctx.saveGState()
    ctx.addPath(pillPath)
    ctx.setStrokeColor(color(15, 22, 45, 0.11))
    ctx.setLineWidth(1.0)
    ctx.strokePath()
    ctx.restoreGState()

    // Crisp dark slate arrow
    ctx.saveGState()
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)
    ctx.setLineWidth(2.6)
    ctx.setStrokeColor(color(20, 26, 42, 0.85))
    ctx.move(to: CGPoint(x: arrowStartX + 3, y: arrowY))
    ctx.addLine(to: CGPoint(x: arrowEndX - 5, y: arrowY))
    ctx.strokePath()

    ctx.move(to: CGPoint(x: arrowEndX - 14, y: arrowY - 8.5))
    ctx.addLine(to: CGPoint(x: arrowEndX - 4, y: arrowY))
    ctx.addLine(to: CGPoint(x: arrowEndX - 14, y: arrowY + 8.5))
    ctx.strokePath()
    ctx.restoreGState()

    // 5. Crisp Header Typography ("Navigator" + "Drag to Applications to install")
    ctx.saveGState()
    ctx.translateBy(x: 0, y: logicalHeight)
    ctx.scaleBy(x: 1, y: -1)

    let titleFontMain = NSFont.systemFont(ofSize: 25, weight: .semibold)
    let titleStr = NSMutableAttributedString(string: "Navigator", attributes: [
        .font: titleFontMain,
        .foregroundColor: NSColor(calibratedRed: 0.06, green: 0.07, blue: 0.11, alpha: 0.96),
        .kern: -0.5,
    ])
    let titleSize = titleStr.size()
    titleStr.draw(at: NSPoint(x: (logicalWidth - titleSize.width) / 2.0, y: logicalHeight - 40 - titleSize.height))

    let subFont = NSFont.systemFont(ofSize: 13.5, weight: .regular)
    let subStr = NSAttributedString(string: "Drag to Applications to install", attributes: [
        .font: subFont,
        .foregroundColor: NSColor(calibratedRed: 0.32, green: 0.36, blue: 0.45, alpha: 0.88),
    ])
    let subSize = subStr.size()
    subStr.draw(at: NSPoint(x: (logicalWidth - subSize.width) / 2.0, y: logicalHeight - 77 - subSize.height))

    ctx.restoreGState()

    // Subtle top edge crisp white hairline
    ctx.setFillColor(color(255, 255, 255, 0.7))
    ctx.fill(CGRect(x: 0, y: 0, width: logicalWidth, height: 1))

    NSGraphicsContext.restoreGraphicsState()

    guard let pngData = rep.representation(using: .png, properties: [:]) else {
        fputs("Failed to encode PNG\n", stderr)
        exit(1)
    }
    do {
        try pngData.write(to: URL(fileURLWithPath: path))
    } catch {
        fputs("Failed to write \(path): \(error)\n", stderr)
        exit(1)
    }
}

render(scale: 1.0, to: out1x)
render(scale: 2.0, to: out2x)
print("Generated DMG backgrounds: \(out1x) (660x420) and \(out2x) (1320x840)")
