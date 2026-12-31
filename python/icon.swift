import AppKit

let dir = URL(fileURLWithPath: CommandLine.arguments[1])
for size in [16, 18, 32, 128, 256, 512] {
  let menu = size == 18
  for scale in 1...2 {
    let px = size * scale
    let bmp = NSBitmapImageRep(
      bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
      hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: bmp)
    let x = NSAffineTransform()
    x.scale(by: CGFloat(px) / 1024)
    x.concat()
    if menu {
      let zoom = NSAffineTransform()
      zoom.translateX(by: -204.8, yBy: -204.8)
      zoom.scale(by: 1.4)
      zoom.concat()
      NSColor.black.set()
    } else {
    let bg = NSBezierPath(
      roundedRect: NSRect(x: 92, y: 92, width: 840, height: 840), xRadius: 190, yRadius: 190)
    NSGradient(
      starting: NSColor(red: 0.03, green: 0.76, blue: 0.97, alpha: 1),
      ending: NSColor(red: 0.16, green: 0.22, blue: 0.86, alpha: 1))!.draw(in: bg, angle: -65)
    NSColor.white.set()
    }
    for angle in [0, 180] {
      let p = NSBezierPath()
      p.appendArc(
        withCenter: NSPoint(x: 512, y: 512), radius: 263, startAngle: CGFloat(angle + 23),
        endAngle: CGFloat(angle + 149))
      p.lineWidth = menu ? 76 : 64
      p.lineCapStyle = .round
      p.stroke()
      let arrow = NSBezierPath()
      arrow.move(to: NSPoint(x: 191, y: 772))
      arrow.line(to: NSPoint(x: 245, y: 551))
      arrow.line(to: NSPoint(x: 431, y: 684))
      arrow.close()
      arrow.fill()
      let t = NSAffineTransform()
      t.translateX(by: 512, yBy: 512)
      t.rotate(byDegrees: 180)
      t.translateX(by: -512, yBy: -512)
      t.concat()
    }
    let check = NSBezierPath()
    check.move(to: NSPoint(x: 390, y: 514))
    check.line(to: NSPoint(x: 478, y: 422))
    check.line(to: NSPoint(x: 642, y: 603))
    check.lineWidth = menu ? 76 : 64
    check.lineCapStyle = .round
    check.lineJoinStyle = .round
    check.stroke()
    NSGraphicsContext.current = nil
    try bmp.representation(using: .png, properties: [:])!.write(
      to: (menu ? dir.deletingLastPathComponent() : dir).appendingPathComponent((menu ? "MenuTemplate" : "icon_\(size)x\(size)") + (scale == 2 ? "@2x" : "") + ".png"))
  }
}
