//! Sweep three loops from the orb onto the contours of the bundled SVGs.
use super::*;
use std::{f64::consts::TAU, sync::LazyLock};

type Stroke = Vec<[i16; 2]>;
static TRACES: LazyLock<HashMap<String, Vec<Stroke>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../icons/traces.json")).expect("embedded icon paths")
});

// A moving boundary leaves the exact SVG behind it while the remaining
// length of the strand is still coiled around the tilted orb.
fn strand(i: usize, u: f64, phase: f64, x: f64, y: f64) -> (f64, f64) {
    let lock = smoothstep(u * 0.52, u * 0.52 + 0.30, phase);
    if lock >= 1. {
        return (x, y);
    }
    let (sin, cos) = (TAU * (u + i as f64 / 3.) + phase * 1.6).sin_cos();
    let h = 11.8 * cos;
    let v = (i as f64 - 1.) * 5.4 - 6.2 * sin;
    let dx = 0.6 * h + 0.8 * v;
    let dy = 0.6 * v - 0.8 * h;
    (dx + (x - dx) * lock, dy + (y - dy) * lock)
}

pub(super) fn draw(id: &str, x: f64, y: f64, size: f64, phase: f64, alpha: f64) {
    let opacity = alpha * smoothstep(0., 0.21, phase) * smoothstep(1., 0.77, phase);
    if opacity <= 0.004 {
        return;
    }
    let strokes = TRACES.get(id).unwrap_or_else(|| &TRACES["fallback"]);
    let scale = size / 240.;
    let detail = smoothstep(0.24, 0.82, phase);
    for (i, hue) in ORB_HUES.iter().enumerate() {
        let path = NSBezierPath::bezierPath();
        path.setLineJoinStyle(NSLineJoinStyle::Round);
        path.setLineCapStyle(NSLineCapStyle::Round);
        for (k, stroke) in strokes.iter().enumerate().skip(i).step_by(3) {
            let last = stroke.len() - 1;
            // Separate subpaths lift the pen between the holes in a logo.
            let end = if k < 3 {
                last as f64
            } else {
                detail * last as f64
            };
            if end <= 0. {
                continue;
            }
            for j in 0..=end.ceil() as usize {
                let [px, py] = stroke[j];
                let (mut dx, mut dy) = (px as f64, py as f64);
                if j as f64 > end {
                    let [ax, ay] = stroke[j - 1];
                    dx += (ax - px) as f64 * (j as f64 - end);
                    dy += (ay - py) as f64 * (j as f64 - end);
                }
                let (dx, dy) = if k < 3 {
                    strand(i, j as f64 / last as f64, phase, dx * scale, dy * scale)
                } else {
                    (dx * scale, dy * scale)
                };
                let point = NSPoint::new(x + dx, y + dy);
                if j == 0 {
                    path.moveToPoint(point);
                } else {
                    path.lineToPoint(point);
                }
            }
        }
        let color = lerp_color(*hue, TEXT, smoothstep(0.58, 0.98, phase));
        for (width, strength) in [(2.8, 0.16), (1.05, 0.96)] {
            path.setLineWidth(width);
            color_a(color, opacity * strength).setStroke();
            path.stroke();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strands_join_on_every_logo_and_fallback_ring() {
        for id in [
            "openai",
            "claude",
            "gemini",
            "antigravity",
            "cursor",
            "devin",
            "deepseek",
            "grok",
            "kimi",
            "ollama",
            "perplexity",
            "fallback",
        ] {
            let strokes = &TRACES[id];
            for i in 0..3 {
                assert_eq!(strokes[i].last(), strokes[(i + 1) % 3].first(), "{id}");
            }
            for stroke in strokes {
                assert!(stroke.len() >= 2);
                assert!(stroke.iter().flatten().all(|v| (-120..=120).contains(v)));
                for pair in stroke.windows(2) {
                    let dx = (pair[0][0] - pair[1][0]) as f64;
                    let dy = (pair[0][1] - pair[1][1]) as f64;
                    assert!(dx.hypot(dy) < 7., "disconnected stroke in {id}");
                }
            }
        }
    }

    #[test]
    fn trace_settles_on_the_outline_before_the_fill_finishes() {
        assert_eq!(orb::trace_phase(0.), 0.);
        assert_eq!(orb::trace_phase(1.), 1.);
        for n in 0..100 {
            let t = n as f64 / 100.;
            assert!(orb::trace_phase(t) <= orb::trace_phase(t + 0.01));
            assert_eq!(strand(1, t, 0.83, 4., -6.), (4., -6.));
        }
    }
}
