// Regenerate the cross-platform icon set from the editable vector. Run from the project root.
import AppKit
import Foundation

let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
let out = root.appendingPathComponent("assets", isDirectory:true)
let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
let set = tmp.appendingPathComponent("MySkills.iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
defer { try? FileManager.default.removeItem(at: tmp) }

guard let source = NSImage(contentsOf: out.appendingPathComponent("MySkills-Chart.svg")) else {
    fatalError("Cannot load the MySkills vector")
}

func png(side: Int, mac: Bool = false) -> Data {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: side, pixelsHigh: side,
        bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
        colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    defer { NSGraphicsContext.restoreGraphicsState() }
    let context = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = context
    context.shouldAntialias = true
    context.imageInterpolation = .high
    let inset = mac ? (CGFloat(side) * 100 / 1024).rounded() : 0
    let bounds = NSRect(x: 0, y: 0, width: side, height: side).insetBy(dx: inset, dy: inset)
    source.draw(in: bounds, from: .zero, operation: .copy, fraction: 1.0)
    return rep.representation(using: .png, properties: [:])!
}

for side in [64, 256, 1024] {
    let filename = side == 1024 ? "MySkills.png" : "MySkills-\(side).png"
    try png(side: side).write(to: out.appendingPathComponent(filename), options: .atomic)
}

// Windows ICO stores a PNG for each physical size. Zero indicates 256 pixels.
let sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
var directory = Data([0, 0, 1, 0, UInt8(sizes.count), 0])
var payload = Data()
func le32(_ n: Int) -> Data {
    var value = UInt32(n).littleEndian
    return withUnsafeBytes(of: &value) { Data($0) }
}
for size in sizes {
    let dim = UInt8(truncatingIfNeeded: size)
    let bytes = png(side: size)
    directory.append(Data([dim, dim, 0, 0, 1, 0, 32, 0]))
    directory.append(le32(bytes.count))
    directory.append(le32(6 + 16 * sizes.count + payload.count))
    payload.append(bytes)
}
try (directory + payload).write(to: out.appendingPathComponent("MySkills.ico"), options: .atomic)

for size in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let name = "icon_\(size)x\(size)" + (scale == 2 ? "@2x" : "") + ".png"
        let image = png(side: size * scale, mac: true)
        try image.write(to: set.appendingPathComponent(name))
        if size == 256 && scale == 1 {
            try image.write(to: out.appendingPathComponent("MySkills-Dock.png"), options: .atomic)
        }
    }
}
let pack = Process()
pack.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
pack.arguments = ["-c","icns",set.path,"-o",out.appendingPathComponent("MySkills-Chart.icns").path]
try pack.run()
pack.waitUntilExit()
if pack.terminationStatus != 0 { exit(pack.terminationStatus) }
