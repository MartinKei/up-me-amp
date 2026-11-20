// Generator of the up-me-amp app icon (original design): a midnight-blue rounded square with
// a lowercase "uma" in Helvetica Neue Italic (a macOS system font; no font file in the repo).
// Usage: swift app/icon/make-icon.swift <size> <out.png>   (the master size is 1024)
// Layout: the Apple icon grid; the tile is 824/1024 of the canvas, centered, corner radius
// 185/1024 (continuous corners); the rest of the canvas stays transparent.
import AppKit
import CoreText

let args = CommandLine.arguments
guard args.count == 3, let size = Int(args[1]), size > 0 else {
    FileHandle.standardError.write(Data("usage: make-icon.swift <size> <out.png>\n".utf8))
    exit(2)
}
let out = URL(fileURLWithPath: args[2])
let s = CGFloat(size) / 1024 // all values below are on the 1024 grid

func rgb(_ hex: UInt32, _ a: CGFloat = 1) -> CGColor {
    CGColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255,
            blue: CGFloat(hex & 0xff) / 255, alpha: a)
}

guard let ctx = CGContext(data: nil, width: size, height: size, bitsPerComponent: 8, bytesPerRow: 0,
                          space: CGColorSpace(name: CGColorSpace.sRGB)!,
                          bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { exit(1) }
ctx.setShouldAntialias(true)
ctx.interpolationQuality = .high

// Tile: midnight blue with a restrained vertical light (lighter at the top).
let tile = CGRect(x: 100 * s, y: 100 * s, width: 824 * s, height: 824 * s)
let path = NSBezierPath(roundedRect: tile, xRadius: 185 * s, yRadius: 185 * s).cgPath
ctx.saveGState()
ctx.addPath(path)
ctx.clip()
let gradient = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: [rgb(0x1E2C52), rgb(0x111A36)] as CFArray,
                          locations: [0, 1])!
ctx.drawLinearGradient(gradient, start: CGPoint(x: 0, y: tile.maxY), end: CGPoint(x: 0, y: tile.minY), options: [])
// A thin inner edge, slightly lighter at the top, so the tile reads on dark backgrounds.
ctx.addPath(path)
ctx.setLineWidth(6 * s)
ctx.setStrokeColor(rgb(0x8FA6D9, 0.16))
ctx.strokePath()
ctx.restoreGState()

// Text: "uma", regular-weight italic, pale cool foreground, centered on its glyph bounds.
guard let font = CTFontCreateWithNameAndOptions("HelveticaNeue-Italic" as CFString, 360 * s, nil, [])
        as CTFont?, (CTFontCopyPostScriptName(font) as String) == "HelveticaNeue-Italic" else {
    FileHandle.standardError.write(Data("Helvetica Neue Italic is not available\n".utf8))
    exit(1)
}
let text = NSAttributedString(string: "uma", attributes: [
    NSAttributedString.Key(kCTFontAttributeName as String): font,
    NSAttributedString.Key(kCTForegroundColorAttributeName as String): rgb(0xDCE6F5),
    NSAttributedString.Key(kCTKernAttributeName as String): -4 * s,
])
let line = CTLineCreateWithAttributedString(text)
let bounds = CTLineGetImageBounds(line, ctx)
ctx.textPosition = CGPoint(x: tile.midX - bounds.midX, y: tile.midY - bounds.midY)
CTLineDraw(line, ctx)

guard let image = ctx.makeImage(),
      let dest = CGImageDestinationCreateWithURL(out as CFURL, "public.png" as CFString, 1, nil) else { exit(1) }
CGImageDestinationAddImage(dest, image, nil)
guard CGImageDestinationFinalize(dest) else { exit(1) }
