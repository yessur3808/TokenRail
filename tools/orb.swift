// Regenerate the shared animation atlases with: swift -O tools/orb.swift
import Foundation
import CoreGraphics
import ImageIO

let columns = 12, rows = 10
let tau = 2 * Double.pi
typealias Light = SIMD3<Double>
let hues = [Light(1,0.05,0.10), Light(1,0.11,0.37), Light(0.46,0.20,1),
            Light(0.11,0.50,1), Light(0.035,1,0.98)]

// Vary the axis of each filament along a meridian. Project the front
// and back halves separately through their depth-dependent brightness.
func render(_ phase: Double, size: Int, lightMode: Bool) -> [Light] {
    let scale = Double(size) / 40
    let center = (Double(size) - 1) / 2
    let radius = 14.6 * scale
    let spread = Int(4 * scale)
    var pixels = [Light](repeating: .zero, count: size * size)
    let angle = -1.08 + 0.52 * cos(phase)
    let tilt = 0.64 + 0.21 * sin(phase)
    let samples = 380
    for strand in 0..<14 {
        let u = Double(strand) / 13
        let latitude = (u - 0.5) * 1.92
        let i = min(3, Int(4 * u))
        let hue = hues[i] + (hues[i+1] - hues[i]) * (4 * u - Double(i))
        let spin = phase + 4.3 * latitude
        for j in 0..<samples {
            let a = Double(j) * tau / Double(samples)
            let bend = 0.235 * sin(a + spin) + 0.084 * cos(2*a - phase + 6*latitude)
            let r = cos(latitude + bend)
            let x = r * cos(a)
            let y = sin(latitude + bend)
            let z = r * sin(a)
            let v = y * cos(tilt) - z * sin(tilt)
            let depth = y * sin(tilt) + z * cos(tilt)
            let px = center + radius * (x * cos(angle) - v * sin(angle))
            let py = center + radius * (v * cos(angle) + x * sin(angle))
            let sparkle = pow(0.5 + 0.5 * cos(a + spin - 2*phase), 6)
            let gain = (0.39 + 0.28 * depth) * (0.71 + 0.62 * sparkle) * r
            for iy in (Int(py)-spread)...(Int(py)+spread) {
                for ix in (Int(px)-spread)...(Int(px)+spread) {
                    let dx = px - Double(ix), dy = py - Double(iy)
                    let d = (dx*dx + dy*dy) / (scale*scale)
                    let energy = exp(-d * (lightMode ? 4.3 : 2.9)) + (lightMode ? 0.009 : 0.043) * exp(-d * 0.28)
                    pixels[iy*size+ix] += hue * (gain * energy)
                }
            }
        }
    }
    return pixels
}

for lightMode in [false, true] {
    // Preserve separation between narrow ink strokes on high-DPI screens.
    let size = lightMode ? 64 : 40
    let width = columns * size, height = rows * size
    var buffer = [UInt8](repeating: 0, count: width*height*4)
    for f in 0..<(columns*rows) {
        let frame = render(tau * Double(f) / Double(columns*rows), size: size, lightMode: lightMode)
        for (i, light) in frame.enumerated() {
            let x = f % columns * size + i % size
            let y = f / columns * size + i / size
            let k = (y*width+x)*4
            if lightMode {
                // On pale glass use ink density. Overlapping strands deepen
                // instead of adding up to white at the poles.
                let density = light.sum()
                guard density > 0 else { continue }
                let ink = (light.x * Light(0.78, 0.01, 0.51)
                         + light.y * Light(0.0, 0.56, 0.70)
                         + light.z * Light(0.12, 0.02, 0.94)) / density
                let alpha = 1 - exp(-density * 1.2)
                let depth = 0.73 + 0.27 * exp(-max(0, density - 3) * 0.3)
                for c in 0..<3 {
                    buffer[k+c] = UInt8(255 * ink[c] * depth * alpha)
                }
                buffer[k+3] = UInt8(255 * alpha)
            } else {
                for c in 0..<3 {
                    buffer[k+c] = UInt8(255 * (1 - exp(-1.1 * light[c])))
                }
                buffer[k+3] = max(buffer[k],buffer[k+1],buffer[k+2])
            }
        }
    }
    let data = CGDataProvider(data: Data(buffer) as CFData)!
    let image = CGImage(width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
        bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!,
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue),
        provider: data, decode: nil, shouldInterpolate: true, intent: .defaultIntent)!
    let file = URL(fileURLWithPath: lightMode ? "icons/orb-light.png" : "icons/orb.png")
    let dst = CGImageDestinationCreateWithURL(file as CFURL, "public.png" as CFString, 1, nil)!
    CGImageDestinationAddImage(dst,image,nil)
    precondition(CGImageDestinationFinalize(dst))
}
