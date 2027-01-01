//! Fluid AppKit vector rendering driven by the on-demand spring engine.
mod extras;
mod icons;
pub use icons::Icons;
mod trace;
use super::*;
use crate::{
    anim::{
        Anim, CARD_WIDTH, MINIMAL_CARD_WIDTH, is_minimal_pill, rail_layout, rail_pill_height,
        smoothstep,
    },
    update::{UpdateState, Version},
};
use objc2::runtime::AnyObject;
use std::collections::HashMap;

/// Dark and light sRGB values. Resolve against the current drawing appearance
/// so the native backdrop and the foreground change in the same AppKit pass.
#[derive(Clone, Copy)]
struct Color(u32, u32);

fn is_light() -> bool {
    appearance_is_light(&NSAppearance::currentDrawingAppearance())
}

pub(super) fn appearance_is_light(appearance: &NSAppearance) -> bool {
    let name = appearance.name();
    // AppKit exports immutable appearance name constants.
    unsafe {
        &*name == NSAppearanceNameAqua
            || &*name == NSAppearanceNameAccessibilityHighContrastAqua
            || &*name == NSAppearanceNameVibrantLight
            || &*name == NSAppearanceNameAccessibilityHighContrastVibrantLight
    }
}

const SURFACE: Color = Color(0x141519, 0xe5e9f0);
const MINIMAL_SURFACE: Color = Color(0x06070a, 0xf2f4f8);
const MINIMAL_TRACK: Color = Color(0x282a30, 0xd2d7e2);
const TEXT: Color = Color(0xf8f8fa, 0x151922);
const DIM: Color = Color(0xb1b5bf, 0x414957);
const MUTE: Color = Color(0x989da9, 0x505867);
const LINE: Color = Color(0x303237, 0xced3dd);
const MINT: Color = Color(0x69e1c1, 0x006c59);
const AMBER: Color = Color(0xffc456, 0x995300);
const RED: Color = Color(0xff6477, 0xb1193c);
const PURPLE: Color = Color(0xb9a0ff, 0x6c41cb);
const ACCENT: Color = Color(0x5282ff, 0x2256d6);
const SLIDER_START: Color = Color(0x9a75ff, 0x5322ce);
const SLIDER_END: Color = Color(0x46dcff, 0x0054b5);

const W_REGULAR: f64 = 0.0;
const W_MEDIUM: f64 = 0.23;
const W_SEMIBOLD: f64 = 0.30;

fn color_a(c: Color, alpha: f64) -> Retained<NSColor> {
    let c = if is_light() { c.1 } else { c.0 };
    let channel = |n: u32| ((c >> n) & 255) as f64 / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(
        channel(16),
        channel(8),
        channel(0),
        alpha.clamp(0.0, 1.0),
    )
}

fn lerp_color(a: Color, b: Color, t: f64) -> Color {
    Color(mix_rgb(a.0, b.0, t), mix_rgb(a.1, b.1, t))
}

fn mix_rgb(a: u32, b: u32, t: f64) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| {
        let ca = ((a >> shift) & 255) as f64;
        let cb = ((b >> shift) & 255) as f64;
        (ca + (cb - ca) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn rounded_a(r: NSRect, radius: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 || r.size.width <= 0.0 || r.size.height <= 0.0 {
        return;
    }
    let rad = radius
        .min(r.size.width * 0.5)
        .min(r.size.height * 0.5)
        .max(0.0);
    color_a(c, alpha).setFill();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, rad, rad).fill()
}

fn rounded_stroke_a(r: NSRect, radius: f64, c: Color, alpha: f64, width: f64) {
    if alpha <= 0.004 || r.size.width <= width || r.size.height <= width {
        return;
    }
    let inset = width * 0.5;
    let ir = rect(
        r.origin.x + inset,
        r.origin.y + inset,
        r.size.width - width,
        r.size.height - width,
    );
    let rad = (radius - inset)
        .min(ir.size.width * 0.5)
        .min(ir.size.height * 0.5)
        .max(0.0);
    let p = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(ir, rad, rad);
    p.setLineWidth(width);
    color_a(c, alpha).setStroke();
    p.stroke();
}

/// Grouped translucent card surface for macOS-style Settings sections.
fn card_a(r: NSRect, radius: f64, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let light = is_light();
    rounded_a(
        r,
        radius,
        Color(0xffffff, 0xffffff),
        alpha * if light { 0.66 } else { 0.055 },
    );
    rounded_stroke_a(
        r,
        radius,
        Color(0xffffff, 0x151922),
        alpha * if light { 0.08 } else { 0.09 },
        1.0,
    );
}

fn inset_line_a(x: f64, y: f64, width: f64, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let light = is_light();
    rounded_a(
        rect(x, y, width, 1.0),
        0.0,
        Color(0xffffff, 0x151922),
        alpha * if light { 0.08 } else { 0.075 },
    );
}

fn row_hover_a(r: NSRect, radius: f64, hover: f64, alpha: f64) {
    let a = alpha * hover.clamp(0.0, 1.0);
    if a <= 0.004 {
        return;
    }
    let light = is_light();
    rounded_a(
        r,
        radius,
        Color(0xffffff, 0x151922),
        a * if light { 0.045 } else { 0.065 },
    );
}

fn pill_btn_a(r: NSRect, radius: f64, hover: f64, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let h = hover.clamp(0.0, 1.0);
    let light = is_light();
    if light {
        rounded_a(
            r,
            radius,
            Color(0xffffff, 0xffffff),
            alpha * (0.64 + 0.28 * h),
        );
        rounded_stroke_a(
            r,
            radius,
            Color(0x151922, 0x151922),
            alpha * (0.10 + 0.08 * h),
            1.0,
        );
    } else {
        rounded_a(
            r,
            radius,
            Color(0xffffff, 0xffffff),
            alpha * (0.075 + 0.075 * h),
        );
        rounded_stroke_a(
            r,
            radius,
            Color(0xffffff, 0xffffff),
            alpha * (0.11 + 0.09 * h),
            1.0,
        );
    }
}

fn gradient_pill_a(r: NSRect, radius: f64, start: Color, end: Color, alpha: f64) {
    if alpha <= 0.004 || r.size.width <= 0.5 || r.size.height <= 0.5 {
        return;
    }
    let rad = radius
        .min(r.size.width * 0.5)
        .min(r.size.height * 0.5)
        .max(0.0);
    NSGraphicsContext::saveGraphicsState_class();
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(r, rad, rad).addClip();
    let steps = (r.size.width / 8.0).ceil().clamp(4.0, 32.0) as usize;
    let step_w = r.size.width / steps as f64;
    for i in 0..steps {
        let t = (i as f64 + 0.5) / steps as f64;
        color_a(lerp_color(start, end, t), alpha).setFill();
        NSBezierPath::fillRect(rect(
            r.origin.x + i as f64 * step_w,
            r.origin.y,
            step_w + 0.75,
            r.size.height,
        ));
    }
    NSGraphicsContext::restoreGraphicsState_class();
}

fn circle_a(x: f64, y: f64, r: f64, c: Color, alpha: f64) {
    rounded_a(rect(x - r, y - r, r * 2.0, r * 2.0), r, c, alpha)
}

fn line_a(x: f64, y: f64, width: f64, alpha: f64) {
    rounded_a(rect(x, y, width, 1.0), 0.0, LINE, alpha)
}

fn measure_w(s: &str, size: f64, weight: f64) -> f64 {
    unsafe {
        let font = NSFont::systemFontOfSize_weight(size, weight);
        let attrs =
            NSDictionary::<NSString, AnyObject>::from_slices(&[NSFontAttributeName], &[&font]);
        let label = NSMutableAttributedString::initWithString_attributes(
            NSMutableAttributedString::alloc(),
            &NSString::from_str(s),
            Some(&attrs),
        );
        label.size().width
    }
}

#[allow(clippy::too_many_arguments)]
fn text_w(
    s: &str,
    x: f64,
    y: f64,
    size: f64,
    weight: f64,
    c: Color,
    alpha: f64,
    align: f64,
    width: f64,
    tabular: bool,
) {
    if alpha <= 0.004 || width <= 0.0 {
        return;
    }
    let fg = color_a(c, alpha);
    unsafe {
        let font = if tabular {
            NSFont::monospacedDigitSystemFontOfSize_weight(size, weight)
        } else {
            NSFont::systemFontOfSize_weight(size, weight)
        };
        let attrs = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[&font, &fg],
        );
        let layout = |text: &str| {
            NSMutableAttributedString::initWithString_attributes(
                NSMutableAttributedString::alloc(),
                &NSString::from_str(text),
                Some(&attrs),
            )
        };
        let mut label = layout(s);
        let mut measured = label.size();
        let mut end = s.len();
        while measured.width > width && end > 0 {
            end = s[..end].char_indices().next_back().unwrap().0;
            label = layout(&format!("{}…", &s[..end]));
            measured = label.size();
        }
        label.drawAtPoint(NSPoint::new(
            x - measured.width * align,
            y - measured.height / 2.0,
        ));
    }
}

#[allow(clippy::too_many_arguments)]
fn text_a(
    s: &str,
    x: f64,
    y: f64,
    size: f64,
    c: Color,
    alpha: f64,
    align: f64,
    width: f64,
    numeric: bool,
) {
    if alpha <= 0.004 || width <= 0.0 {
        return;
    }
    let fg = color_a(c, alpha);
    // Both values are immutable objects of the types required by these AppKit keys.
    unsafe {
        let attributes = |pt: f64| {
            let font = if numeric {
                // Rounded, tabular numerals keep the counter steady during refresh.
                // Give compact currency and token strings a little more weight.
                let weight = -0.18 - 0.41 * smoothstep(9., 20., pt);
                let base = NSFont::monospacedDigitSystemFontOfSize_weight(pt, weight);
                base.fontDescriptor()
                    .fontDescriptorWithDesign(NSFontDescriptorSystemDesignRounded)
                    .and_then(|d| NSFont::fontWithDescriptor_size(&d, pt))
                    .unwrap_or(base)
            } else {
                NSFont::systemFontOfSize_weight(pt, if pt >= 13.0 { -0.15 } else { 0.0 })
            };
            NSDictionary::<NSString, AnyObject>::from_slices(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[&font, &fg],
            )
        };
        // Shape the percent sign with the number so it shares its baseline
        // and participates in width fitting, including "<0.1%" and ">99.9%".
        let layout = |text: &str, pt: f64| {
            let label = NSMutableAttributedString::initWithString_attributes(
                NSMutableAttributedString::alloc(),
                &NSString::from_str(text),
                Some(&attributes(pt)),
            );
            if numeric && text.ends_with('%') {
                let unit = pt.min((pt * 0.65).max(10.));
                label.setAttributes_range(
                    Some(&attributes(unit)),
                    NSRange::new(label.length() - 1, 1),
                );
            }
            label
        };
        let mut pt = size;
        let mut label = layout(s, pt);
        let mut measured = label.size();
        while numeric && measured.width > width && pt > 8.0 {
            pt = (pt * width / measured.width).min(pt - 0.5).max(8.0);
            label = layout(s, pt);
            measured = label.size();
        }
        let mut end = s.len();
        while measured.width > width && end > 0 {
            end = s[..end].char_indices().next_back().unwrap().0;
            label = layout(&format!("{}…", &s[..end]), pt);
            measured = label.size();
        }
        label.drawAtPoint(NSPoint::new(
            x - measured.width * align,
            y - measured.height / 2.0,
        ));
    }
}

fn left_a(s: &str, x: f64, y: f64, size: f64, c: Color, alpha: f64, w: f64) {
    text_a(s, x, y, size, c, alpha, 0.0, w, false);
}
fn mid_a(s: &str, x: f64, y: f64, size: f64, c: Color, alpha: f64, w: f64) {
    text_a(s, x, y, size, c, alpha, 0.5, w, false);
}
fn right_a(s: &str, x: f64, y: f64, size: f64, c: Color, alpha: f64, w: f64) {
    text_a(s, x, y, size, c, alpha, 1.0, w, false);
}

fn panel(path: &NSBezierPath, opacity: f64) {
    color_a(SURFACE, opacity).setFill();
    path.fill();
    NSGraphicsContext::saveGraphicsState_class();
    path.addClip();
    color_a(TEXT, 0.13 + (1.0 - opacity) * 0.14).setStroke();
    path.setLineWidth(1.5);
    path.stroke();
    NSGraphicsContext::restoreGraphicsState_class();
}

fn minimal_panel(path: &NSBezierPath, bg: Color, opacity: f64) {
    color_a(bg, opacity).setFill();
    path.fill();
    NSGraphicsContext::saveGraphicsState_class();
    path.addClip();
    color_a(TEXT, 0.11 + (1.0 - opacity) * 0.13).setStroke();
    path.setLineWidth(1.25);
    path.stroke();
    NSGraphicsContext::restoreGraphicsState_class();
}

/// Tight circular drop shadow sized so it never clips inside the 68pt Minimal rail canvas.
fn soft_gear_shadow(r: NSRect, alpha: f64) {
    if alpha <= 0.004 || r.size.width <= 1.0 {
        return;
    }
    let rad = r.size.width * 0.5;
    let scale = if is_light() { 0.55 } else { 1.0 };
    for (expand, dy, op) in [(1.5, 1.5, 0.24), (4.0, 2.8, 0.13), (7.5, 4.2, 0.055)] {
        rounded_a(
            rect(
                r.origin.x - expand,
                r.origin.y - expand + dy,
                r.size.width + expand * 2.0,
                r.size.height + expand * 2.0,
            ),
            rad + expand,
            Color(0x000000, 0x0d121d),
            alpha * op * scale,
        );
    }
}

/// Soft layered macOS-style drop shadow behind floating Minimal cards and buttons.
fn soft_card_shadow(r: NSRect, radius: f64, alpha: f64) {
    if alpha <= 0.004 || r.size.width <= 1.0 || r.size.height <= 1.0 {
        return;
    }
    let light = is_light();
    let scale = if light { 0.55 } else { 1.0 };
    for (expand, dy, op) in [
        (1.5, 1.5, 0.22),
        (4.0, 3.0, 0.14),
        (7.0, 4.5, 0.085),
        (10.5, 6.0, 0.045),
        (14.0, 7.5, 0.02),
    ] {
        rounded_a(
            rect(
                r.origin.x - expand,
                r.origin.y - expand + dy,
                r.size.width + expand * 2.0,
                r.size.height + expand * 2.0,
            ),
            radius + expand,
            Color(0x000000, 0x0d121d),
            alpha * op * scale,
        );
    }
}

/// Semantic traffic-light usage color matching the Minimal rings and popover bars:
/// emerald green (low) -> luminous yellow (mid) -> coral orange-red (high) -> crimson (100%).
fn usage_color(frac: f64) -> Color {
    let f = frac.clamp(0.0, 1.0);
    let green = Color(0x2dd873, 0x16a34a);
    let yellow = Color(0xe5de28, 0xca8a04);
    let orange = Color(0xea5b2b, 0xd9480f);
    let red = Color(0xff453a, 0xdc2626);
    if f <= 0.32 {
        green
    } else if f <= 0.50 {
        lerp_color(green, yellow, (f - 0.32) / 0.18)
    } else if f <= 0.58 {
        yellow
    } else if f <= 0.74 {
        lerp_color(yellow, orange, (f - 0.58) / 0.16)
    } else {
        lerp_color(orange, red, (f - 0.74) / 0.26)
    }
}

fn minimal_arc_path(x: f64, y: f64, rad: f64, frac: f64) -> Retained<NSBezierPath> {
    let sweep = frac.clamp(0.0, 1.0) * std::f64::consts::TAU;
    let steps = ((sweep / std::f64::consts::TAU) * 64.0)
        .ceil()
        .clamp(6.0, 64.0) as usize;
    let p = NSBezierPath::bezierPath();
    for step in 0..=steps {
        let a = sweep * step as f64 / steps as f64;
        let (sin, cos) = a.sin_cos();
        let pt = NSPoint::new(x + sin * rad, y - cos * rad);
        if step == 0 {
            p.moveToPoint(pt);
        } else {
            p.lineToPoint(pt);
        }
    }
    p.setLineCapStyle(NSLineCapStyle::Round);
    p.setLineJoinStyle(NSLineJoinStyle::Round);
    p
}

/// Crisp continuous circular track + semantic-colored progress arc for the Minimal pill.
fn minimal_ring(x: f64, y: f64, f: Option<f64>, alpha: f64, hover: f64) {
    if alpha <= 0.004 {
        return;
    }
    let rad = 17.5;
    let track =
        NSBezierPath::bezierPathWithOvalInRect(rect(x - rad, y - rad, rad * 2.0, rad * 2.0));
    track.setLineWidth(3.1);
    color_a(MINIMAL_TRACK, alpha * (0.92 + 0.08 * hover)).setStroke();
    track.stroke();

    let Some(frac) = f else {
        return;
    };
    if frac <= 0.001 {
        return;
    }
    let accent = usage_color(frac);
    let arc = minimal_arc_path(x, y, rad, frac);
    if hover > 0.01 {
        arc.setLineWidth(6.2);
        color_a(accent, alpha * 0.18 * hover).setStroke();
        arc.stroke();
    }
    arc.setLineWidth(3.3 + hover * 0.25);
    color_a(accent, alpha).setStroke();
    arc.stroke();
}

fn minimal_progress_bar(x: f64, y: f64, width: f64, height: f64, frac: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 || width <= 0.0 {
        return;
    }
    let r = height * 0.5;
    rounded_a(rect(x, y, width, height), r, MINIMAL_TRACK, alpha);
    let f = frac.clamp(0.0, 1.0);
    if f > 0.001 {
        let fill_w = (width * f).max(height).min(width);
        rounded_a(rect(x, y, fill_w, height), r, c, alpha);
    }
}

fn provider(name: &str) -> (&'static str, Color) {
    let n = name.to_lowercase();
    for (terms, id, c) in [
        (
            &["gpt", "openai", "codex", "o1-", "o3-", "o4-"][..],
            "openai",
            PURPLE,
        ),
        (
            &["claude", "anthropic"],
            "claude",
            Color(0xff9d7a, 0xbd502c),
        ),
        (&["gemini", "gemma"], "gemini", Color(0x81b3ff, 0x205fc8)),
        (&["devin"], "devin", Color(0x72dcff, 0x007999)),
        (&["deepseek"], "deepseek", Color(0x598cff, 0x215abd)),
        (&["kimi", "moonshot"], "kimi", Color(0xffae54, 0x9d5100)),
        (&["decider", "perplexity", "sonar"], "perplexity", MINT),
        (
            &["ollama", "llama", "lmstudio", "vllm", "mlx", "local"],
            "ollama",
            Color(0xb8ed76, 0x45751c),
        ),
        (&["grok", "xai"], "grok", Color(0xe6e8ee, 0x444a56)),
        (&["qwen"], "", Color(0x7c6cff, 0x5946c6)),
        (&["mistral", "codestral"], "", Color(0xff8a3d, 0xbb4d07)),
        (&["antigravity"], "antigravity", Color(0x81b3ff, 0x205fc8)),
        (&["cursor"], "cursor", Color(0x6ee7ff, 0x006e88)),
        (&["windsurf"], "", Color(0x6ee7ff, 0x006e88)),
    ] {
        if terms.iter().any(|t| n.contains(t)) {
            return (id, c);
        }
    }
    ("", MINT)
}

/// An agent can host models from multiple providers. Keep the provider
/// centered and use the agent mark only when it adds information.
fn source_badge(name: &str, provider_id: &str) -> Option<&'static str> {
    match name.split_once(" · ")?.0 {
        "Cursor" if provider_id != "cursor" => Some("Cursor"),
        "Antigravity" if provider_id != "antigravity" => Some("Antigravity"),
        _ => None,
    }
}

// Share the three unfolding strands with the progress arcs and activity bars.
const ORB_HUES: [Color; 3] = [
    Color(0xff528e, 0xae106a),
    Color(0xb58aff, 0x5322ce),
    Color(0x48f4ff, 0x0054b5),
];

const GUIDE: Color = Color(TEXT.0, 0x607391);

fn meter_color(t: f64) -> Color {
    let [pink, violet, blue] = ORB_HUES;
    if t < 0.5 {
        lerp_color(pink, violet, t * 2.)
    } else {
        lerp_color(violet, blue, t * 2. - 1.)
    }
}

// The popover material already tints the backdrop. Add local contrast
// only when the desktop could overwhelm the fine dots and the glyph.
fn dial_backing(opacity: f64, blur: u8) -> f64 {
    let exposure = (1. - opacity) * (1. - 0.6 * f64::from(blur.min(100)) / 100.);
    if exposure <= 0.29 {
        0.
    } else {
        1. - 0.29 / exposure
    }
}

fn ring(x: f64, y: f64, f: Option<f64>, alpha: f64, hover: f64, minimal: bool, backing: f64) {
    if alpha <= 0.004 {
        return;
    }
    let (rad, count) = if minimal { (18.5, 28) } else { (15., 24) };
    let light = is_light();
    let backing = if light {
        0.48 + 0.52 * backing
    } else {
        backing
    };
    circle_a(x, y, rad + 3.5, Color(SURFACE.0, 0xffffff), alpha * backing);
    // A bare icon has no quota. An empty dotted track means a known 0%.
    let Some(f) = f else {
        return;
    };
    let guide_alpha = if light { 0.51 } else { 0.48 } + 0.08 * hover;
    let progress = f.clamp(0., 1.) * count as f64;
    let guide = NSBezierPath::bezierPath();
    // Span the filled arc, with a minimum of two intervals so that the
    // first fractional dot stays stable while the ring grows.
    let span = (progress - 1.).max(2.);
    for i in 0..count {
        let angle = std::f64::consts::TAU * i as f64 / count as f64;
        let (sin, cos) = angle.sin_cos();
        let (cx, cy) = (x + sin * rad, y - cos * rad);
        let amount = (progress - i as f64).clamp(0., 1.);
        let t = (i as f64 / span).min(1.);
        let r = 0.80 + (0.45 + 0.32 * t) * amount + hover * 0.10;
        if amount == 0. {
            guide.appendBezierPathWithOvalInRect(rect(cx - r, cy - r, 2. * r, 2. * r));
        } else {
            let accent = meter_color(t);
            circle_a(
                cx,
                cy,
                r,
                if amount == 1. {
                    accent
                } else {
                    lerp_color(GUIDE, accent, amount)
                },
                alpha * (guide_alpha + (1. - guide_alpha) * amount),
            );
        }
    }
    color_a(GUIDE, alpha * guide_alpha).setFill();
    guide.fill();
}

fn pin(x: f64, y: f64, active_t: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let p = NSBezierPath::bezierPath();
    p.moveToPoint(NSPoint::new(x - 3.0, y - 6.0));
    for (dx, dy) in [
        (3.0, -6.0),
        (3.0, -4.0),
        (2.0, -4.0),
        (2.0, -1.0),
        (4.0, 2.0),
        (-4.0, 2.0),
        (-2.0, -1.0),
        (-2.0, -4.0),
        (-3.0, -4.0),
    ] {
        p.lineToPoint(NSPoint::new(x + dx, y + dy));
    }
    p.closePath();
    if active_t > 0.01 {
        color_a(c, alpha * active_t).setFill();
        p.fill();
    }
    p.moveToPoint(NSPoint::new(x, y + 2.0));
    p.lineToPoint(NSPoint::new(x, y + 6.0));
    let stroke_col = lerp_color(DIM, c, active_t);
    color_a(stroke_col, alpha).setStroke();
    p.setLineWidth(1.2);
    p.stroke();
}

fn refresh_icon(x: f64, y: f64, alpha: f64, hover: f64, turn: f64) {
    circle_a(x, y, 15.0, TEXT, alpha * 0.08 * hover);
    let (sin, cos) = (turn * std::f64::consts::TAU).sin_cos();
    let point = |dx: f64, dy: f64| NSPoint::new(x + dx * cos - dy * sin, y + dx * sin + dy * cos);
    let path = NSBezierPath::bezierPath();
    // One clockwise arc, ending in a short arrow at the upper right.
    path.moveToPoint(point(6.8, 1.5));
    path.curveToPoint_controlPoint1_controlPoint2(
        point(-7.0, 0.0),
        point(5.0, 9.6),
        point(-7.0, 8.5),
    );
    path.curveToPoint_controlPoint1_controlPoint2(
        point(5.1, -4.8),
        point(-7.0, -6.5),
        point(0.6, -9.3),
    );
    path.lineToPoint(point(7.0, -2.9));
    path.lineToPoint(point(7.0, -7.4));
    path.moveToPoint(point(7.0, -2.9));
    path.lineToPoint(point(2.5, -2.9));
    path.setLineCapStyle(NSLineCapStyle::Round);
    path.setLineJoinStyle(NSLineJoinStyle::Round);
    path.setLineWidth(1.0);
    let tint = if turn.fract() > 0.0 {
        MINT
    } else {
        lerp_color(Color(0xd1d3d8, 0x333a44), TEXT, hover)
    };
    color_a(tint, alpha).setStroke();
    path.stroke();
}

fn gear(x: f64, y: f64, vis: f64, hover: f64) {
    gear_sized(x, y, vis, hover, 0.83, true);
}

fn gear_sized(x: f64, y: f64, vis: f64, hover: f64, scale: f64, hover_disc: bool) {
    let alpha = vis.clamp(0.0, 1.0);
    if alpha <= 0.004 {
        return;
    }
    if hover_disc {
        circle_a(x, y, 15.0, TEXT, alpha * 0.08 * hover);
    }
    let angle_offset = hover * 0.28;
    let p = NSBezierPath::bezierPath();
    for i in 0..32 {
        let a = std::f64::consts::TAU * i as f64 / 32.0 + angle_offset;
        let r = (if i % 4 < 2 { 10.0 } else { 7.8 }) * scale;
        let point = NSPoint::new(x + r * a.cos(), y + r * a.sin());
        if i == 0 {
            p.moveToPoint(point)
        } else {
            p.lineToPoint(point)
        }
    }
    p.closePath();
    let hole = 3.2 * scale;
    p.appendBezierPathWithOvalInRect(rect(x - hole, y - hole, hole * 2.0, hole * 2.0));
    let fg = lerp_color(Color(0xe6e8ee, 0x262c36), TEXT, hover);
    color_a(fg, alpha).setStroke();
    p.setLineJoinStyle(NSLineJoinStyle::Round);
    p.setLineWidth(1.25 * scale);
    p.stroke();
}

/// Crisp vector × glyph centered at `(x, y)`.
fn close_glyph(x: f64, y: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let p = NSBezierPath::bezierPath();
    let d = 3.9;
    p.moveToPoint(NSPoint::new(x - d, y - d));
    p.lineToPoint(NSPoint::new(x + d, y + d));
    p.moveToPoint(NSPoint::new(x + d, y - d));
    p.lineToPoint(NSPoint::new(x - d, y + d));
    p.setLineCapStyle(NSLineCapStyle::Round);
    p.setLineWidth(1.45);
    color_a(c, alpha).setStroke();
    p.stroke();
}

/// Crisp vector left (`dir = -1`) or right (`dir = 1`) chevron.
fn chevron_glyph(x: f64, y: f64, dir: f64, size: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let p = NSBezierPath::bezierPath();
    p.moveToPoint(NSPoint::new(x - dir * size * 0.45, y - size));
    p.lineToPoint(NSPoint::new(x + dir * size * 0.55, y));
    p.lineToPoint(NSPoint::new(x - dir * size * 0.45, y + size));
    p.setLineCapStyle(NSLineCapStyle::Round);
    p.setLineJoinStyle(NSLineJoinStyle::Round);
    p.setLineWidth(1.45);
    color_a(c, alpha).setStroke();
    p.stroke();
}

fn down_chevron_glyph(x: f64, y: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let p = NSBezierPath::bezierPath();
    p.moveToPoint(NSPoint::new(x - 3.2, y - 1.4));
    p.lineToPoint(NSPoint::new(x, y + 1.9));
    p.lineToPoint(NSPoint::new(x + 3.2, y - 1.4));
    p.setLineCapStyle(NSLineCapStyle::Round);
    p.setLineJoinStyle(NSLineJoinStyle::Round);
    p.setLineWidth(1.35);
    color_a(c, alpha).setStroke();
    p.stroke();
}

fn plus_glyph(x: f64, y: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let p = NSBezierPath::bezierPath();
    let d = 3.7;
    p.moveToPoint(NSPoint::new(x - d, y));
    p.lineToPoint(NSPoint::new(x + d, y));
    p.moveToPoint(NSPoint::new(x, y - d));
    p.lineToPoint(NSPoint::new(x, y + d));
    p.setLineCapStyle(NSLineCapStyle::Round);
    p.setLineWidth(1.45);
    color_a(c, alpha).setStroke();
    p.stroke();
}

/// Compact sliders glyph for quick model budget/rate editing.
fn edit_glyph(x: f64, y: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let p = NSBezierPath::bezierPath();
    p.moveToPoint(NSPoint::new(x - 4.8, y - 2.6));
    p.lineToPoint(NSPoint::new(x + 4.8, y - 2.6));
    p.moveToPoint(NSPoint::new(x - 4.8, y + 2.6));
    p.lineToPoint(NSPoint::new(x + 4.8, y + 2.6));
    p.setLineCapStyle(NSLineCapStyle::Round);
    p.setLineWidth(1.25);
    color_a(c, alpha).setStroke();
    p.stroke();
    circle_a(x + 1.8, y - 2.6, 1.85, c, alpha);
    circle_a(x - 1.8, y + 2.6, 1.85, c, alpha);
}

/// Minimal 11px icons for the four Settings tabs (Rail, Models, Costs, Style).
fn tab_icon(index: usize, x: f64, y: f64, c: Color, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    match index {
        0 => {
            // Right-edge rail glyph
            let outer = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                rect(x - 5.5, y - 5.0, 11.0, 10.0),
                2.5,
                2.5,
            );
            outer.setLineWidth(1.25);
            color_a(c, alpha).setStroke();
            outer.stroke();
            let bar = NSBezierPath::bezierPath();
            bar.moveToPoint(NSPoint::new(x + 1.6, y - 4.5));
            bar.lineToPoint(NSPoint::new(x + 1.6, y + 4.5));
            bar.setLineWidth(1.2);
            bar.stroke();
            circle_a(x + 3.5, y - 1.7, 0.75, c, alpha);
            circle_a(x + 3.5, y + 1.5, 0.75, c, alpha);
        }
        1 => {
            // 2×2 models grid
            for (dx, dy) in [(-4.8, -4.8), (0.8, -4.8), (-4.8, 0.8), (0.8, 0.8)] {
                rounded_stroke_a(rect(x + dx, y + dy, 4.4, 4.4), 1.3, c, alpha, 1.2);
            }
        }
        2 => {
            // 3 rising usage bars
            for (dx, h) in [(-4.2, 4.6), (-1.1, 7.6), (2.0, 10.2)] {
                rounded_a(rect(x + dx, y + 5.1 - h, 2.2, h), 1.0, c, alpha);
            }
        }
        _ => {
            // 4-point sparkle for Style / Glass
            let p = NSBezierPath::bezierPath();
            let r = 5.3;
            let k = 1.45;
            p.moveToPoint(NSPoint::new(x, y - r));
            p.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(x + r, y),
                NSPoint::new(x + 0.3, y - k),
                NSPoint::new(x + k, y - 0.3),
            );
            p.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(x, y + r),
                NSPoint::new(x + k, y + 0.3),
                NSPoint::new(x + 0.3, y + k),
            );
            p.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(x - r, y),
                NSPoint::new(x - 0.3, y + k),
                NSPoint::new(x - k, y + 0.3),
            );
            p.curveToPoint_controlPoint1_controlPoint2(
                NSPoint::new(x, y - r),
                NSPoint::new(x - k, y - 0.3),
                NSPoint::new(x - 0.3, y - k),
            );
            p.closePath();
            color_a(c, alpha).setFill();
            p.fill();
            circle_a(x + 4.4, y - 4.0, 1.15, c, alpha * 0.85);
        }
    }
}

/// Tiny 7-bar hairline sparkline showing the last 7 days' relative activity.
fn sparkline_bars(x: f64, y_bottom: f64, bars: [f64; 7], alpha: f64) {
    if alpha <= 0.004 || bars.iter().all(|&v| v <= 0.0) {
        return;
    }
    let max_h = 12.0;
    for (i, v) in bars.iter().enumerate() {
        let h = (2.0 + v.clamp(0.0, 1.0) * (max_h - 2.0)).round();
        let bx = x + i as f64 * 3.0;
        let (color, opacity) = if *v <= 0. {
            (GUIDE, 0.36)
        } else {
            (meter_color(i as f64 / 6.), if i == 6 { 1. } else { 0.82 })
        };
        rounded_a(rect(bx, y_bottom - h, 2.0, h), 1.0, color, alpha * opacity);
    }
}

/// Refined macOS-style sliding pill switch with crisp white thumb.
fn toggle_switch(x: f64, y: f64, t: f64, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let t = t.clamp(0.0, 1.0);
    let light = is_light();
    let track_r = rect(x, y, 36.0, 20.0);
    let off_col = Color(0x3a3d47, 0xb9c1ce);
    let track_col = lerp_color(off_col, ACCENT, t);
    rounded_a(track_r, 10.0, track_col, alpha);
    if !light && t < 0.99 {
        rounded_stroke_a(
            track_r,
            10.0,
            Color(0xffffff, 0xffffff),
            alpha * 0.10 * (1.0 - t),
            1.0,
        );
    }
    let knob_x = x + 10.0 + t * 16.0;
    circle_a(
        knob_x,
        y + 10.5,
        7.8,
        Color(0x000000, 0x151922),
        alpha * if light { 0.14 } else { 0.24 },
    );
    circle_a(knob_x, y + 10.0, 7.5, Color(0xffffff, 0xffffff), alpha);
}

pub struct Canvas<'a> {
    pub swipe: &'a swipe::Swipe,
    pub icons: &'a mut Icons,
    pub hits: &'a mut Vec<(NSRect, Action)>,
    pub canvas_w: f64,
    pub canvas_h: f64,
    pub opacity: f64,
}

impl Canvas<'_> {
    fn hit(&mut self, r: NSRect, a: Action) {
        self.hits.push((r, a))
    }

    pub fn paint(&mut self, s: &State, a: &Anim, update: &UpdateState) {
        self.hits.clear();
        let right = self.canvas_w;
        let center_y = self.canvas_h * 0.5;

        let shape = glass::Shape::new(s, a, NSSize::new(right, self.canvas_h));
        let rail_alpha = a.effective_rail_alpha(s);

        if shape.minimal_pill {
            // 1. Floating speech-bubble hover card with elevated drop shadow
            if let Some(card_path) = shape.card_outline()
                && shape.reveal > 0.005
            {
                let shadow_a = smoothstep(0.15, 0.85, shape.reveal) * rail_alpha;
                soft_card_shadow(shape.card, 16.0, shadow_a);
                minimal_panel(&card_path, MINIMAL_SURFACE, self.opacity);
                NSGraphicsContext::saveGraphicsState_class();
                card_path.addClip();
                self.paint_hover_card(s, a, shape, rail_alpha);
                NSGraphicsContext::restoreGraphicsState_class();
            }

            // 2. Floating circular Settings button below the Minimal pill
            if let (Some(gear_rect), Some(gear_path)) = (shape.gear, shape.gear_outline())
                && shape.gear_alpha > 0.01
            {
                let ga = shape.gear_alpha;
                let gr = gear_rect.size.width * 0.5;
                let gcx = gear_rect.origin.x + gr;
                let gcy = gear_rect.origin.y + gr;
                soft_gear_shadow(gear_rect, ga);
                minimal_panel(&gear_path, MINIMAL_SURFACE, self.opacity * ga);
                if a.gear_hover.value > 0.01 {
                    circle_a(gcx, gcy, gr - 1.0, TEXT, ga * 0.08 * a.gear_hover.value);
                }
                gear_sized(gcx, gcy, ga, a.gear_hover.value, 0.96, false);
                if matches!(update, UpdateState::Available(_)) {
                    circle_a(gcx + 12.0, gcy - 12.0, 3.2, MINT, ga);
                }
                if s.screen == Screen::Rail {
                    self.hit(
                        rect(
                            gear_rect.origin.x - 4.0,
                            gear_rect.origin.y - 4.0,
                            gear_rect.size.width + 8.0,
                            gear_rect.size.height + 8.0,
                        ),
                        Action::Sidebar,
                    );
                }
            }

            // 3. Main edge-docked Minimal pill shell (smoothly morphs surface into Settings)
            let shell_path = shape.shell_outline();
            let shell_bg = lerp_color(
                MINIMAL_SURFACE,
                SURFACE,
                a.settings_alpha.value.clamp(0.0, 1.0),
            );
            minimal_panel(&shell_path, shell_bg, self.opacity);
            NSGraphicsContext::saveGraphicsState_class();
            shell_path.addClip();
            NSBezierPath::clipRect(shape.shell);

            let dot_a = a.effective_dot_alpha();
            if dot_a > 0.004 {
                let max_frac = s
                    .rail_visible()
                    .map(|i| s.rail_summary(i))
                    .filter(|r| r.limit_label().is_some())
                    .map(|r| r.fraction())
                    .fold(0.0_f64, f64::max);
                if max_frac >= 0.8 {
                    let tint = if max_frac >= 1.0 { RED } else { AMBER };
                    rounded_a(
                        rect(
                            right - anim::HANDLE_WIDTH / 2. - 4.,
                            center_y + 15.0,
                            8.0,
                            2.0,
                        ),
                        1.0,
                        tint,
                        dot_a,
                    );
                }
            }

            if rail_alpha > 0.004 {
                self.paint_rail_contents(s, a, update, right, center_y, rail_alpha);
            }

            let settings_alpha = a.effective_settings_alpha();
            if settings_alpha > 0.004 {
                self.paint_settings_contents(s, a, update, right, center_y, settings_alpha);
            }
            NSGraphicsContext::restoreGraphicsState_class();
            return;
        }

        let outline = shape.outline();
        panel(&outline, self.opacity);
        NSGraphicsContext::saveGraphicsState_class();
        outline.addClip();
        if shape.reveal > 0.005 {
            self.paint_hover_card(s, a, shape, rail_alpha);
        }
        NSBezierPath::clipRect(shape.shell);

        // 3. Keep threshold alerts visible just beneath the composited orb.
        let dot_a = a.effective_dot_alpha();
        if dot_a > 0.004 {
            let max_frac = s
                .rail_visible()
                .map(|i| s.rail_summary(i))
                .filter(|r| r.limit_label().is_some())
                .map(|r| r.fraction())
                .fold(0.0_f64, f64::max);
            if max_frac >= 0.8 {
                let tint = if max_frac >= 1.0 { RED } else { AMBER };
                rounded_a(
                    rect(
                        right - anim::HANDLE_WIDTH / 2. - 4.,
                        center_y + 15.0,
                        8.0,
                        2.0,
                    ),
                    1.0,
                    tint,
                    dot_a,
                );
            }
        }

        // 4. Rail contents (clipped cleanly to the morphing shell)
        if rail_alpha > 0.004 {
            self.paint_rail_contents(s, a, update, right, center_y, rail_alpha);
        }

        // 5. Settings contents (clipped cleanly to the morphing shell)
        let settings_alpha = a.effective_settings_alpha();
        if settings_alpha > 0.004 {
            self.paint_settings_contents(s, a, update, right, center_y, settings_alpha);
        }
        NSGraphicsContext::restoreGraphicsState_class();
    }

    fn paint_hover_card(&mut self, s: &State, a: &Anim, shape: glass::Shape, rail_alpha: f64) {
        let models = s.db.models();
        let card_open = shape.reveal;
        let card_y = shape.card.origin.y;
        let card_x = shape.card.origin.x;
        // Fade card content in smoothly across the expansion tail.
        let card_content_gate = smoothstep(0.32, 0.94, card_open) * rail_alpha;
        if card_content_gate <= 0.004 {
            return;
        }

        // Subtle horizontal settle as card slides out (mirrored for left-edge docking)
        let slide_x = (1.0 - card_open.min(1.0)) * if shape.reverse { -12.0 } else { 12.0 };

        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(shape.card);

        let swap = a.card_swap.value.clamp(0.0, 1.0);
        let dir = a.card_slide_dir;
        if let Some(prev_idx) = a.card_prev
            && swap < 0.999
        {
            let out_a = smoothstep(0.38, 0.0, swap) * card_content_gate;
            let dy = -dir * 5.0 * swap;
            if let Some(m) = models.get(prev_idx) {
                self.draw_card_details(
                    s,
                    a,
                    prev_idx,
                    m,
                    card_x + slide_x,
                    card_y + dy,
                    out_a,
                    false,
                );
            }
        }

        if let Some(curr_idx) = a.card_curr {
            let in_t = if a.card_prev.is_some() {
                smoothstep(0.38, 1.0, swap)
            } else {
                1.0
            };
            let in_a = in_t * card_content_gate;
            let dy = if a.card_prev.is_some() {
                dir * 5.0 * (1.0 - in_t)
            } else {
                0.0
            };
            if let Some(m) = models.get(curr_idx) {
                let interactive =
                    s.screen == Screen::Rail && s.open() == Some(curr_idx) && card_open > 0.99;
                self.draw_card_details(
                    s,
                    a,
                    curr_idx,
                    m,
                    card_x + slide_x,
                    card_y + dy,
                    in_a,
                    interactive,
                );
            }
        }

        NSGraphicsContext::restoreGraphicsState_class();
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_card_details(
        &mut self,
        s: &State,
        a: &Anim,
        idx: usize,
        m: &Model,
        ox: f64,
        y: f64,
        alpha: f64,
        interactive: bool,
    ) {
        if alpha <= 0.004 {
            return;
        }
        if is_minimal_pill(s.db.settings) {
            self.draw_minimal_card_details(s, a, idx, m, ox, y, alpha, interactive);
            return;
        }
        let prefs = s.db.settings;
        let summary = s.rail_summary(idx);
        let c = provider(&m.name).1;
        let width = CARD_WIDTH;
        let pin_t = s
            .rail_visible()
            .position(|i| i == idx)
            .map_or(0.0, |slot| a.pin_active[slot].value.clamp(0.0, 1.0));
        let (mut name, source) = m.display_labels();
        let group = s.rail_name(idx);
        if !group.is_empty() {
            name = group;
        } else if prefs.minimal && summary.managed && !source.is_empty() {
            let agent = if m.antigravity_model().is_some() {
                "Antigravity"
            } else {
                &source
            };
            name.push_str(&format!(" · {agent}"));
        } else if m.antigravity_model().is_none()
            && let Some((_, mode)) = source.split_once(" · ")
        {
            name.push_str(&format!(" · {mode}"));
        }
        let col = ox + 18.0;
        let (freshness, reset, prediction) = anim::card_info(s, idx);
        let bottom = y + anim::card_height(s, idx) - 18.;
        if !prediction.is_empty() {
            left_a(prediction, col, bottom, 11.5, PURPLE, alpha, width - 36.);
        }
        let time_y = bottom - if prediction.is_empty() { 0. } else { 18. };
        if !freshness.is_empty() || !reset.is_empty() {
            left_a(freshness, col, time_y, 11., DIM, alpha, 127.);
            right_a(reset, ox + width - 18., time_y, 11., TEXT, alpha, 147.);
        }
        if prefs.minimal && prefs.compact && !summary.managed && summary.limit_label().is_some() {
            right_a(
                &summary.percent(),
                ox + width - 44.,
                y + 22.,
                13.,
                PURPLE,
                alpha,
                60.,
            );
            left_a(&name, col, y + 22., 15., TEXT, alpha, width - 125.);
        } else {
            left_a(&name, col, y + 22.0, 15.0, TEXT, alpha, width - 64.0);
        }
        pin(ox + width - 23.0, y + 22.0, pin_t, c, alpha);
        if interactive {
            self.hit(rect(ox + width - 46.0, y, 46.0, 44.0), Action::Pin(idx));
        }

        let period = match prefs.period {
            Period::Today => "today",
            Period::Week => "in 7 days",
            Period::Month => "in 30 days",
        };
        if summary.managed {
            let split = col + 146.0;
            let base = m.antigravity_model();
            let quota = match summary.account.map(|q| q.window) {
                Some(WindowKind::Week) => "Weekly quota used",
                Some(WindowKind::Session) => "Session quota used",
                Some(_) => "Account quota used",
                None => "Including cache reads",
            };
            left_a(
                &format!("New tokens {period}"),
                col,
                y + 48.0,
                11.5,
                DIM,
                alpha,
                120.0,
            );
            left_a(quota, split, y + 48.0, 11.5, DIM, alpha, 130.0);
            text_a(
                &exact_tokens(summary.headline()),
                col,
                y + 70.,
                24.,
                TEXT,
                alpha,
                0.,
                122.,
                true,
            );
            let secondary = if summary.use_token_fallback() {
                exact_tokens(summary.tokens)
            } else {
                summary.percent()
            };
            text_a(
                &secondary,
                split,
                y + 70.,
                24.,
                if secondary == "—" { DIM } else { ORB_HUES[2] },
                alpha,
                0.,
                128.,
                true,
            );
            line_a(col, y + 90.0, width - 36.0, alpha);
            if let Some(base) = base.filter(|_| summary.account.is_none()) {
                let text = if summary.tokens == 0 {
                    format!("No live quota · No tokens recorded {period}")
                } else {
                    let modes = s
                        .db
                        .models()
                        .iter()
                        .filter(|other| !other.hidden() && other.antigravity_model() == Some(base))
                        .map(|other| {
                            let (_, source) = other.display_labels();
                            let label = source
                                .split_once(" · ")
                                .map_or("Standard", |(_, mode)| mode);
                            format!(
                                "{label} {}",
                                compact(other.summary(s.day, prefs.period).headline())
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("   ·   ");
                    format!("No live quota · {modes}")
                };
                left_a(&text, col, y + 108.0, 11.5, DIM, alpha, width - 36.0);
            } else if let Some(q) = summary.account {
                let origin = if m.snapshot_quota {
                    "Snapshot"
                } else {
                    "Shared"
                };
                let mut reset = format!("{origin} · Resets {}", q.reset_label());
                if prefs.verbose
                    && let Some(week) = q.weekly
                {
                    reset.push_str(&format!("  ·  Week {}", quota_percent(week)));
                }
                left_a(&reset, col, y + 108.0, 11.5, DIM, alpha, width - 36.0);
            } else {
                left_a(
                    &m.last_account.map_or_else(
                        || {
                            if summary.tokens == 0 {
                                format!("No live quota · No tokens recorded {period}")
                            } else {
                                "No live quota · Showing local tokens".into()
                            }
                        },
                        |q| q.historical_label(),
                    ),
                    col,
                    y + 108.0,
                    11.5,
                    DIM,
                    alpha,
                    width - 36.0,
                );
            }
            if prefs.verbose && summary.tokens > 0 {
                for (offset, label, value) in [
                    (0.0, "Input", summary.input),
                    (47.0, "Output", summary.output),
                    (94.0, "Cache write", summary.write),
                    (165.0, "Cache read", summary.cached),
                    (233.0, "Total", summary.tokens),
                ] {
                    let x = col + offset;
                    left_a(label, x, y + 137.0, 10.5, DIM, alpha, 61.0);
                    left_a(&compact(value), x, y + 156.0, 12.0, TEXT, alpha, 46.0);
                }
            }
            return;
        }

        left_a(
            if source.is_empty() {
                match prefs.period {
                    Period::Today => "Today",
                    Period::Week => "Last 7 days",
                    Period::Month => "Last 30 days",
                }
            } else {
                &source
            },
            col,
            y + 41.0,
            11.5,
            DIM,
            alpha,
            width - 36.0,
        );
        let token = (prefs.display == Display::Tokens || summary.budget == 0.0)
            && !(summary.tokens == 0 && summary.spent > 0.0);
        let spent = if token {
            exact_tokens(summary.tokens)
        } else {
            summary.money_label(prefs)
        };
        let left_value = if token && summary.cap > 0 {
            exact_tokens(summary.cap.saturating_sub(summary.tokens))
        } else {
            summary.left(prefs)
        };
        for (j, (value, desc)) in [
            (spent, if token { "Tokens" } else { "Spent" }),
            (
                left_value,
                if token && summary.cap == 0 {
                    "Funds left"
                } else {
                    "Left"
                },
            ),
        ]
        .iter()
        .enumerate()
        {
            let step = (width - 16.0) * 0.5;
            let col = ox + 18.0 + j as f64 * step;
            text_a(
                value,
                col,
                y + 65.0,
                22.0,
                TEXT,
                alpha,
                0.,
                step - 2.0,
                true,
            );
            left_a(desc, col, y + 85.0, 11.5, DIM, alpha, 80.0);
        }

        // High-signal single-line telemetry caption (tok/s, cache savings, burn pace, reasoning, calls)
        let caption = summary.card_caption(prefs, prefs.period, storage::day_progress());
        if !caption.is_empty() {
            let cap_col = if caption.contains("tok/s") || caption.contains("saved") {
                MINT
            } else if caption.starts_with("Pace ") {
                AMBER
            } else {
                MUTE
            };
            left_a(
                &caption,
                ox + 18.0,
                y + 109.0,
                11.5,
                cap_col,
                alpha,
                width - 28.0,
            );
        }
        if prefs.verbose {
            let split = format!(
                "In {}  ·  Out {}  ·  Cache {}",
                compact(summary.input),
                compact(summary.output),
                compact(summary.cached)
            );
            left_a(
                &split,
                ox + 18.0,
                y + 136.0,
                11.5,
                TEXT,
                alpha,
                width - 28.0,
            );
            sparkline_bars(ox + 18.0, y + 163.0, m.sparkline(s.day), alpha);
            let mut trend = String::from("7 days");
            if summary.calls > 0 {
                trend.push_str(&format!(
                    "  ·  {} {}",
                    compact(summary.calls),
                    summary.call_unit()
                ));
            }
            if summary.reasoning > 0 {
                trend.push_str(&format!("  ·  {} think", compact(summary.reasoning)));
            }
            left_a(&trend, ox + 46.0, y + 157.0, 11.0, DIM, alpha, width - 54.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_minimal_card_details(
        &mut self,
        s: &State,
        a: &Anim,
        idx: usize,
        m: &Model,
        ox: f64,
        y: f64,
        alpha: f64,
        interactive: bool,
    ) {
        let prefs = s.db.settings;
        let summary = s.rail_summary(idx);
        let width = MINIMAL_CARD_WIDTH;
        let pad = 16.0;
        let col = ox + pad;
        let inner_w = width - pad * 2.0;
        let right_x = ox + width - pad;

        let pin_t = s
            .rail_visible()
            .position(|i| i == idx)
            .map_or(0.0, |slot| a.pin_active[slot].value.clamp(0.0, 1.0));
        let (mut name, source) = m.display_labels();
        let group = s.rail_name(idx);
        let title = if !group.is_empty() {
            format!("{group} Usage")
        } else {
            if summary.managed && !source.is_empty() {
                let agent = if m.antigravity_model().is_some() {
                    "Antigravity"
                } else {
                    &source
                };
                if name.eq_ignore_ascii_case(agent) {
                    name = format!("{agent} Usage");
                }
            } else if matches!(
                name.to_lowercase().as_str(),
                "claude"
                    | "openai"
                    | "codex"
                    | "gemini"
                    | "deepseek"
                    | "kimi"
                    | "devin"
                    | "grok"
                    | "perplexity"
            ) {
                name.push_str(" Usage");
            }
            name
        };

        // Header: crisp provider mark + title + pin
        let header_y = y + 20.0;
        self.icons.draw(
            &m.name,
            col + 7.5,
            header_y,
            15.0,
            alpha,
            prefs.appearance.colored_icons,
        );
        text_w(
            &title,
            col + 21.0,
            header_y,
            13.0,
            W_SEMIBOLD,
            TEXT,
            alpha,
            0.0,
            inner_w - 44.0,
            false,
        );
        let pin_accent = if summary.limit_label().is_some() {
            usage_color(summary.fraction())
        } else {
            provider(&m.name).1
        };
        pin(ox + width - 19.0, header_y, pin_t, pin_accent, alpha);
        if interactive {
            self.hit(rect(ox + width - 40.0, y, 40.0, 38.0), Action::Pin(idx));
        }

        let (freshness, reset_info, prediction) = anim::card_info(s, idx);
        let period = match prefs.period {
            Period::Today => "today",
            Period::Week => "7d",
            Period::Month => "30d",
        };

        // Block 1: Primary quota / budget / token meter
        let primary_label = if summary.managed {
            match summary.account.map(|q| q.window) {
                Some(WindowKind::Session) => "Current session",
                Some(WindowKind::Week) => "Weekly limit",
                Some(_) => "Account quota",
                None => "Tokens used",
            }
        } else if summary.budget > 0.0 {
            match prefs.period {
                Period::Today => "Daily budget",
                Period::Week => "7-day budget",
                Period::Month => "30-day budget",
            }
        } else if summary.cap > 0 {
            match prefs.period {
                Period::Today => "Daily cap",
                Period::Week => "7-day cap",
                Period::Month => "30-day cap",
            }
        } else {
            "Usage"
        };
        let primary_right = if !reset_info.is_empty() {
            reset_info.to_string()
        } else if let Some(q) = summary.account {
            format!("Resets {}", q.reset_label())
        } else if !source.is_empty() {
            source.clone()
        } else {
            match prefs.period {
                Period::Today => "Today",
                Period::Week => "Last 7 days",
                Period::Month => "Last 30 days",
            }
            .into()
        };

        let b1_y = y + 41.0;
        text_w(
            primary_label,
            col,
            b1_y,
            10.5,
            W_MEDIUM,
            lerp_color(DIM, TEXT, 0.72),
            alpha,
            0.0,
            116.0,
            false,
        );
        text_w(
            &primary_right,
            right_x,
            b1_y,
            10.0,
            W_REGULAR,
            DIM,
            alpha,
            1.0,
            116.0,
            true,
        );

        let has_limit = summary.limit_label().is_some();
        let primary_frac = if has_limit {
            summary.fraction().clamp(0.0, 1.0)
        } else if summary.tokens > 0 {
            1.0
        } else {
            0.0
        };
        let primary_color = if has_limit {
            usage_color(summary.fraction())
        } else {
            Color(0x2dd873, 0x16a34a)
        };
        minimal_progress_bar(
            col,
            b1_y + 10.0,
            inner_w,
            5.5,
            primary_frac,
            primary_color,
            alpha,
        );

        let primary_sub_left = if has_limit {
            if !summary.managed && summary.budget > 0.0 {
                format!(
                    "{} used · {}",
                    summary.percent(),
                    summary.money_label(prefs)
                )
            } else {
                format!("{} used", summary.percent())
            }
        } else {
            format!("{} new tokens", exact_tokens(summary.headline()))
        };
        let primary_sub_right = if !summary.managed && (summary.budget > 0.0 || summary.cap > 0) {
            format!("{} left", summary.left(prefs))
        } else {
            String::new()
        };
        text_w(
            &primary_sub_left,
            col,
            b1_y + 26.0,
            10.5,
            W_REGULAR,
            DIM,
            alpha,
            0.0,
            if primary_sub_right.is_empty() {
                inner_w
            } else {
                inner_w - 86.0
            },
            true,
        );
        if !primary_sub_right.is_empty() {
            text_w(
                &primary_sub_right,
                right_x,
                b1_y + 26.0,
                10.0,
                W_REGULAR,
                MUTE,
                alpha,
                1.0,
                84.0,
                true,
            );
        }

        // Block 2: Weekly all-models quota (matching reference), prompt cache bar, or compact stats
        let mut cursor_y = b1_y + 47.0;
        let has_second_bar =
            summary.account.and_then(|q| q.weekly).is_some() || summary.cache_hit_rate().is_some();
        if let Some(week) = summary.account.and_then(|q| q.weekly) {
            text_w(
                "All models",
                col,
                cursor_y,
                10.5,
                W_MEDIUM,
                lerp_color(DIM, TEXT, 0.72),
                alpha,
                0.0,
                110.0,
                false,
            );
            text_w(
                "Weekly quota",
                right_x,
                cursor_y,
                10.0,
                W_REGULAR,
                DIM,
                alpha,
                1.0,
                118.0,
                false,
            );
            minimal_progress_bar(
                col,
                cursor_y + 10.0,
                inner_w,
                5.5,
                week,
                usage_color(week),
                alpha,
            );
            text_w(
                &format!("{} used", quota_percent(week)),
                col,
                cursor_y + 26.0,
                10.5,
                W_REGULAR,
                DIM,
                alpha,
                0.0,
                110.0,
                true,
            );
            if summary.tokens > 0 {
                text_w(
                    &format!("{} new {period}", compact(summary.headline())),
                    right_x,
                    cursor_y + 26.0,
                    10.0,
                    W_REGULAR,
                    MUTE,
                    alpha,
                    1.0,
                    120.0,
                    true,
                );
            }
            cursor_y += 45.0;
        } else if let Some(hit) = summary.cache_hit_rate() {
            let pct = (hit * 100.0).round() as u64;
            let right_note = if summary.cache_saved >= 0.005 {
                format!("Saved {}", prefs.money(summary.cache_saved))
            } else {
                format!("{} total", compact(summary.tokens))
            };
            text_w(
                "Prompt cache",
                col,
                cursor_y,
                10.5,
                W_MEDIUM,
                lerp_color(DIM, TEXT, 0.72),
                alpha,
                0.0,
                110.0,
                false,
            );
            text_w(
                &right_note,
                right_x,
                cursor_y,
                10.0,
                W_REGULAR,
                if summary.cache_saved >= 0.005 {
                    MINT
                } else {
                    DIM
                },
                alpha,
                1.0,
                118.0,
                true,
            );
            minimal_progress_bar(
                col,
                cursor_y + 10.0,
                inner_w,
                5.5,
                hit,
                Color(0x2dd873, 0x16a34a),
                alpha,
            );
            text_w(
                &format!("{pct}% cached"),
                col,
                cursor_y + 26.0,
                10.5,
                W_REGULAR,
                DIM,
                alpha,
                0.0,
                110.0,
                true,
            );
            if summary.tokens > 0 {
                text_w(
                    &format!("{} new {period}", compact(summary.headline())),
                    right_x,
                    cursor_y + 26.0,
                    10.0,
                    W_REGULAR,
                    MUTE,
                    alpha,
                    1.0,
                    120.0,
                    true,
                );
            }
            cursor_y += 45.0;
        } else if summary.managed || summary.budget > 0.0 || summary.calls > 0 {
            let caption = if summary.managed {
                if summary.tokens > 0 {
                    format!(
                        "{} new · {} total",
                        compact(summary.headline()),
                        compact(summary.tokens)
                    )
                } else {
                    format!("No tokens recorded {period}")
                }
            } else {
                summary.card_caption(prefs, prefs.period, storage::day_progress())
            };
            if !caption.is_empty() {
                text_w(
                    &caption,
                    col,
                    cursor_y + 4.0,
                    10.5,
                    W_REGULAR,
                    DIM,
                    alpha,
                    0.0,
                    inner_w,
                    true,
                );
            }
            cursor_y += 22.0;
        }

        // Optional prediction / freshness footer line
        if !prediction.is_empty() || (!has_second_bar && !freshness.is_empty()) {
            let note = if !prediction.is_empty() {
                prediction
            } else {
                freshness
            };
            let note_col = if !prediction.is_empty() { PURPLE } else { MUTE };
            text_w(
                note,
                col,
                cursor_y + 2.0,
                10.5,
                W_MEDIUM,
                note_col,
                alpha,
                0.0,
                inner_w,
                false,
            );
            cursor_y += 16.0;
        }

        // Optional Verbose token breakdown + 7-day sparkline
        if prefs.verbose && (!summary.managed || summary.tokens > 0) {
            inset_line_a(col, cursor_y + 2.0, inner_w, alpha);
            let split = format!(
                "In {} · Out {} · Cache {}",
                compact(summary.input),
                compact(summary.output),
                compact(summary.cached)
            );
            text_w(
                &split,
                col,
                cursor_y + 16.0,
                10.5,
                W_REGULAR,
                TEXT,
                alpha,
                0.0,
                inner_w,
                true,
            );
            sparkline_bars(col, cursor_y + 41.0, m.sparkline(s.day), alpha);
            let mut trend = String::from("7 days");
            if summary.calls > 0 {
                trend.push_str(&format!(
                    " · {} {}",
                    compact(summary.calls),
                    summary.call_unit()
                ));
            }
            if summary.reasoning > 0 {
                trend.push_str(&format!(" · {} think", compact(summary.reasoning)));
            }
            text_w(
                &trend,
                col + 26.0,
                cursor_y + 35.0,
                10.0,
                W_REGULAR,
                DIM,
                alpha,
                0.0,
                inner_w - 26.0,
                true,
            );
        }
    }

    fn paint_rail_contents(
        &mut self,
        s: &State,
        a: &Anim,
        update: &UpdateState,
        right: f64,
        center_y: f64,
        alpha: f64,
    ) {
        let prefs = s.db.settings;
        let layout = rail_layout(s);
        let pill_h = rail_pill_height(s);
        let top = center_y - pill_h * 0.5;
        let rows = top + layout.header;
        let x = right - layout.width.min(a.shell_w.value);
        let interactive = s.screen == Screen::Rail;
        let minimal_pill = is_minimal_pill(prefs);
        let compact = prefs.minimal && prefs.compact;

        if !minimal_pill {
            let gear_width = if compact { layout.width } else { layout.header };
            let gx = right - gear_width * 0.5;
            // Keep controls inside the growing shell, including on tall rails.
            let header_top = top.max(center_y + a.shell_top.value);
            let gy = header_top + layout.header * 0.5;
            let header_alpha = alpha * smoothstep(0.69, 0.95, 1. - a.dot_alpha.value);
            if !prefs.minimal {
                left_a("TokenRail", x + 16.0, gy, 15.0, TEXT, header_alpha, 130.0);
            }
            let rx = if prefs.minimal {
                x + layout.header * 0.5
            } else {
                gx - layout.header
            };
            if !compact {
                refresh_icon(
                    rx,
                    gy,
                    header_alpha,
                    a.refresh_hover.value,
                    a.refresh_turn.value,
                );
            }
            gear(gx, gy, header_alpha, a.gear_hover.value);
            if matches!(update, UpdateState::Available(_)) {
                circle_a(gx + 10.0, gy - 10.0, 3.0, MINT, header_alpha);
            }
            if interactive {
                self.hit(
                    rect(x, header_top, layout.width - gear_width, layout.header),
                    Action::Refresh,
                );
                self.hit(
                    rect(right - gear_width, header_top, gear_width, layout.header),
                    Action::Sidebar,
                );
            }
        }
        if s.rail_visible().next().is_none() {
            let empty = s.db.models().is_empty();
            mid_a(
                match (prefs.minimal, empty) {
                    (true, true) => "+ Add",
                    (true, false) => "+ Show",
                    (false, true) => "+ Add model",
                    (false, false) => "+ Show models",
                },
                x + layout.width * 0.5,
                rows + layout.row * 0.5,
                13.0,
                MINT,
                alpha,
                layout.width - 14.0,
            );
            if interactive {
                self.hit(
                    rect(x, rows, layout.width, layout.row),
                    if empty { Action::Costs } else { Action::Models },
                );
            }
        }

        let count = s.rail_visible().count();
        let backing = dial_backing(self.opacity, prefs.appearance.blur);
        for (slot, i) in s.rail_visible().enumerate() {
            let progress = a.unfold(slot, count);
            let travel = a.travel(progress, pill_h);
            let phase = orb::trace_phase(progress);
            let trace_alpha = if matches!(s.screen, Screen::Dot | Screen::Rail) {
                1.
            } else {
                alpha
            };
            let alpha = alpha * smoothstep(0.55, 0.93, progress);
            let m = &s.db.models()[i];
            let summary = s.rail_summary(i);
            let slot_mid = rows + (slot as f64 + 0.5) * layout.row;
            let ring_target = if minimal_pill {
                slot_mid - 9.0
            } else {
                slot_mid
            };
            let cy = center_y + (ring_target - center_y) * travel;
            let y = center_y + (slot_mid - center_y) * travel - layout.row * 0.5;
            let (provider_id, c) = provider(&m.name);
            let frac = a.ring_frac[slot].value;
            let hov = a.slot_hover[slot].value.clamp(0.0, 1.0);
            let pinned = a.pin_active[slot].value.clamp(0.0, 1.0);
            let (value, caption) = summary.rail_readout(prefs);
            let money = prefs.display == Display::Money;
            let value_width = if money { 74.0 } else { 52.0 };
            if interactive {
                self.hit(
                    rect(right - layout.width, y, layout.width, layout.row),
                    Action::Pin(i),
                );
            }
            let icon_x = right - a.ring_offset(s, travel);
            let grow = smoothstep(0.59, 0.97, progress);
            let fill = smoothstep(0.64, 0.98, phase);

            if minimal_pill {
                minimal_ring(
                    icon_x,
                    cy,
                    summary.limit_label().map(|_| frac * grow),
                    alpha,
                    hov,
                );
                let diameter = 17.5;
                self.icons.draw(
                    &m.name,
                    icon_x,
                    cy,
                    diameter,
                    alpha * fill,
                    prefs.appearance.colored_icons,
                );
                if phase > 0. && phase < 1. && !a.reduce_motion {
                    let size = if provider_id.is_empty() {
                        34.
                    } else {
                        diameter
                    };
                    trace::draw(provider_id, icon_x, cy, size, phase, trace_alpha);
                }
                let label_a = alpha * smoothstep(0.72, 0.92, travel);
                if let Some(agent) = source_badge(&m.name, provider_id) {
                    let bx = icon_x - 13.5;
                    let by = cy + 12.5;
                    circle_a(bx, by, 8.2, MINIMAL_SURFACE, label_a);
                    circle_a(bx, by, 6.8, Color(0x282a30, 0xffffff), label_a);
                    self.icons.draw(agent, bx, by, 10.0, label_a, false);
                }
                let label_y = cy + 28.5;
                let value_col = if value == "—" {
                    DIM
                } else {
                    lerp_color(Color(0xe6e8ee, 0x151922), TEXT, hov)
                };
                text_a(
                    &value,
                    icon_x,
                    label_y,
                    12.5,
                    value_col,
                    label_a,
                    0.5,
                    layout.width - 10.0,
                    true,
                );
                if pinned > 0.01 {
                    let pin_col = if summary.limit_label().is_some() {
                        usage_color(frac)
                    } else {
                        c
                    };
                    circle_a(icon_x, label_y + 10.5, 2.0, pin_col, label_a * pinned);
                }
                continue;
            }

            let inset = if prefs.minimal { 4.0 } else { 7.0 };
            rounded_a(
                rect(
                    x + inset,
                    y + 2.0,
                    layout.width - inset * 2.0,
                    layout.row - 4.0,
                ),
                if prefs.minimal { 15.0 } else { 11.0 },
                c,
                alpha * hov * 0.12,
            );
            rounded_a(rect(x + inset, cy - 8.0, 2.0, 16.0), 1.0, c, alpha * pinned);
            ring(
                icon_x,
                cy,
                summary.limit_label().map(|_| frac * grow),
                alpha,
                hov,
                prefs.minimal,
                backing,
            );
            let diameter = if prefs.minimal { 24. } else { 16. };
            self.icons.draw(
                &m.name,
                icon_x,
                cy,
                diameter,
                alpha * fill,
                prefs.appearance.colored_icons,
            );
            if phase > 0. && phase < 1. && !a.reduce_motion {
                let size = if provider_id.is_empty() {
                    if prefs.minimal { 37. } else { 30. }
                } else {
                    diameter
                };
                trace::draw(provider_id, icon_x, cy, size, phase, trace_alpha);
            }
            // Delay labels until the rings have cleared their text columns.
            let alpha = alpha * smoothstep(0.72, 0.92, travel);
            if compact {
                if let Some(agent) = source_badge(&m.name, provider_id) {
                    let bx = icon_x - 14.0;
                    let by = cy + 14.0;
                    circle_a(bx, by, 10.5, SURFACE, alpha);
                    circle_a(bx, by, 9.0, Color(0x303138, 0xffffff), alpha);
                    self.icons.draw(agent, bx, by, 13.0, alpha, false);
                }
                continue;
            }
            let (mut title, mut source) = m.display_labels();
            let group = s.rail_name(i);
            if !group.is_empty() {
                title = group;
                source = "Shared quota".into();
            } else if m.antigravity_model().is_some() {
                source = "Antigravity".into();
            }
            // Carry the name with its ring until the rail reaches full width.
            let name_x = icon_x + 24.;
            let text_width = right - name_x - 16.0 - value_width - 4.0;
            left_a(
                &title,
                name_x,
                if source.is_empty() { cy } else { cy - 8.5 },
                13.0,
                TEXT,
                alpha,
                text_width,
            );
            if !source.is_empty() {
                left_a(&source, name_x, cy + 9.0, 11.0, DIM, alpha, text_width);
            }
            text_a(
                &value,
                right - 16.,
                cy - 8.5,
                if money { 16. } else { 19. },
                if value == "—" { DIM } else { TEXT },
                alpha,
                1.,
                value_width,
                true,
            );
            right_a(
                &caption,
                right - 16.0,
                cy + 9.0,
                11.0,
                DIM,
                alpha,
                value_width,
            );
        }
    }

    fn pager(&mut self, s: &State, x: f64, y: f64, width: f64, alpha: f64, interactive: bool) {
        let h = 26.0;
        let r = rect(x - width * 0.5, y - h * 0.5, width, h);
        pill_btn_a(r, h * 0.5, 0.0, alpha);
        chevron_glyph(r.origin.x + 15.0, y, -1.0, 3.6, DIM, alpha);
        chevron_glyph(r.origin.x + width - 15.0, y, 1.0, 3.6, DIM, alpha);
        text_w(
            &format!("Page {} of {}", s.costs_page + 1, s.costs_pages()),
            x,
            y,
            11.0,
            W_MEDIUM,
            TEXT,
            alpha,
            0.5,
            width - 42.0,
            true,
        );
        if interactive {
            self.hit(
                rect(r.origin.x, r.origin.y - 2.0, width * 0.5, h + 4.0),
                Action::Page(-1),
            );
            self.hit(
                rect(x, r.origin.y - 2.0, width * 0.5, h + 4.0),
                Action::Page(1),
            );
        }
    }

    // Share selection geometry between text segments and the layout previews.
    fn segment_track(r: NSRect, count: usize, pos: f64, alpha: f64) -> (f64, f64) {
        let light = is_light();
        let radius = (r.size.height * 0.30).min(9.0);
        rounded_a(
            r,
            radius,
            Color(0x000000, 0x151922),
            alpha * if light { 0.07 } else { 0.28 },
        );
        rounded_stroke_a(
            r,
            radius,
            Color(0xffffff, 0x151922),
            alpha * if light { 0.05 } else { 0.07 },
            1.0,
        );
        let pad = 2.5;
        let step = (r.size.width - pad * 2.0) / count as f64;
        let clamped_pos = pos.clamp(0.0, (count.saturating_sub(1)) as f64);
        let thumb = rect(
            r.origin.x + pad + step * clamped_pos,
            r.origin.y + pad,
            step,
            r.size.height - pad * 2.0,
        );
        let thumb_r = (radius - 2.0).max(5.0);
        if light {
            rounded_a(
                rect(
                    thumb.origin.x,
                    thumb.origin.y + 0.75,
                    thumb.size.width,
                    thumb.size.height,
                ),
                thumb_r,
                Color(0x151922, 0x151922),
                alpha * 0.08,
            );
            rounded_a(thumb, thumb_r, Color(0xffffff, 0xffffff), alpha * 0.96);
            rounded_stroke_a(thumb, thumb_r, Color(0x151922, 0x151922), alpha * 0.09, 1.0);
        } else {
            rounded_a(thumb, thumb_r, Color(0x363a46, 0xffffff), alpha * 0.96);
            rounded_stroke_a(thumb, thumb_r, Color(0xffffff, 0xffffff), alpha * 0.14, 1.0);
        }

        (r.origin.x + pad, step)
    }

    fn layout_picker(&mut self, r: NSRect, a: &Anim, alpha: f64, interactive: bool) {
        let layouts = ["Detailed", "Minimal", "Compact"];
        let pos = a.seg_pos[5].value;
        let (start, step) = Self::segment_track(r, layouts.len(), pos, alpha);
        let y = r.origin.y + 18.;
        let t = a.colored_icons_t.value.clamp(0., 1.);
        for (i, label) in layouts.iter().enumerate() {
            let cx = start + step * (i as f64 + 0.5);
            let active = (1. - (pos - i as f64).abs()).clamp(0., 1.);
            let fg = lerp_color(DIM, TEXT, active);
            if i == 1 {
                // Minimal preview: solid semantic ring with value stacked cleanly below.
                let ry = r.origin.y + 14.0;
                let rad = 8.5;
                let track = NSBezierPath::bezierPathWithOvalInRect(rect(
                    cx - rad,
                    ry - rad,
                    rad * 2.0,
                    rad * 2.0,
                ));
                track.setLineWidth(2.0);
                color_a(MINIMAL_TRACK, alpha).setStroke();
                track.stroke();
                let arc = minimal_arc_path(cx, ry, rad, 0.73);
                arc.setLineWidth(2.2);
                color_a(usage_color(0.73), alpha).setStroke();
                arc.stroke();
                self.icons
                    .draw("Claude", cx, ry, 9.5, alpha * (1. - t), false);
                self.icons.draw("Claude", cx, ry, 9.5, alpha * t, true);
                text_w(
                    "73%",
                    cx,
                    r.origin.y + 29.0,
                    8.5,
                    W_MEDIUM,
                    fg,
                    alpha,
                    0.5,
                    36.0,
                    true,
                );
            } else {
                let icon_x = cx - [36., 0., 0.][i];
                // A fixed example keeps the widths comparable even with no models.
                for dot in 0..18 {
                    let angle = std::f64::consts::TAU * dot as f64 / 18.;
                    let (sin, cos) = angle.sin_cos();
                    let (color, opacity) = if dot < 13 {
                        (meter_color(dot as f64 / 12.), 1.)
                    } else {
                        (DIM, 0.45)
                    };
                    circle_a(
                        icon_x + sin * 10.,
                        y - cos * 10.,
                        0.95,
                        color,
                        alpha * opacity,
                    );
                }
                self.icons
                    .draw("Claude", icon_x, y, 13., alpha * (1. - t), false);
                self.icons.draw("Claude", icon_x, y, 13., alpha * t, true);
                if i == 0 {
                    left_a("Claude", cx - 20., y, 10., fg, alpha, 35.);
                    right_a("72%", cx + 46., y, 10., fg, alpha, 28.);
                }
            }
            text_w(
                label,
                cx,
                r.origin.y + 43.,
                11.5,
                if active > 0.5 { W_SEMIBOLD } else { W_MEDIUM },
                fg,
                alpha,
                0.5,
                step - 6.,
                false,
            );
            if interactive {
                self.hit(
                    rect(start + step * i as f64, r.origin.y, step, r.size.height),
                    Action::Select(5, i),
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn segmented(
        &mut self,
        r: NSRect,
        items: &[&str],
        pos: f64,
        font_size: f64,
        alpha: f64,
        interactive: bool,
        action: impl Fn(usize) -> Action,
    ) {
        let (start, step) = Self::segment_track(r, items.len(), pos, alpha);
        let cy = r.origin.y + r.size.height * 0.5;
        for (i, label) in items.iter().enumerate() {
            let x = start + step * i as f64;
            let active = (1.0 - (pos - i as f64).abs()).clamp(0.0, 1.0);
            let fg = lerp_color(DIM, TEXT, active);
            let weight = if active > 0.5 { W_SEMIBOLD } else { W_MEDIUM };
            text_w(
                label,
                x + step * 0.5,
                cy,
                font_size,
                weight,
                fg,
                alpha,
                0.5,
                step - 6.0,
                false,
            );
            if interactive {
                self.hit(rect(x, r.origin.y, step, r.size.height), action(i));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_settings_contents(
        &mut self,
        s: &State,
        a: &Anim,
        update: &UpdateState,
        right: f64,
        center_y: f64,
        alpha: f64,
    ) {
        let ox = right - anim::SETTINGS_WIDTH + (1.0 - alpha) * 8.0;
        let oy = center_y - anim::SETTINGS_ORIGIN;
        let interactive = matches!(
            s.screen,
            Screen::Sidebar | Screen::Style | Screen::Models | Screen::Costs | Screen::Edit(_)
        );
        let light = is_light();

        let (offset, neighbor) = self.swipe.visuals();
        let progress = offset.abs() / anim::SETTINGS_WIDTH;
        let weight = |panel| {
            let from = f64::from(s.panel == panel);
            neighbor.map_or(from, |p| {
                from + (f64::from(p.state.panel == panel) - from) * progress
            })
        };

        // Close (×) button with crisp vector strokes
        let close_hov = a.close_hover.value.clamp(0.0, 1.0);
        circle_a(
            ox + 366.0,
            oy + HEADER_Y,
            12.0,
            Color(0xffffff, 0x151922),
            alpha
                * if light {
                    0.06 + 0.08 * close_hov
                } else {
                    0.08 + 0.09 * close_hov
                },
        );
        close_glyph(
            ox + 366.0,
            oy + HEADER_Y,
            lerp_color(DIM, TEXT, close_hov),
            alpha,
        );
        if interactive {
            self.hit(rect(ox + 348.0, oy + 8.0, 36.0, 36.0), Action::Cancel);
        }

        // Header: crossfade between the pill tab bar and the model editor header
        let edit_t = a.edit_mode_t.value.clamp(0.0, 1.0);
        let tab_header_a = alpha * (1.0 - edit_t);
        if tab_header_a > 0.004 {
            text_w(
                "Settings",
                ox + 18.0,
                oy + HEADER_Y,
                15.0,
                W_SEMIBOLD,
                TEXT,
                tab_header_a,
                0.0,
                200.0,
                false,
            );

            for (x, title, panel) in [
                (185., "Desktop", SettingsPanel::Desktop),
                (265., "Insights", SettingsPanel::Insights),
            ] {
                let box_rect = rect(ox + x, oy + HEADER_Y - 12., 74., 24.);
                let selected = weight(panel);
                rounded_a(
                    box_rect,
                    9.,
                    lerp_color(MUTE, ACCENT, selected),
                    tab_header_a * (0.09 + 0.11 * selected),
                );
                mid_a(
                    title,
                    ox + x + 37.,
                    oy + HEADER_Y,
                    11.5,
                    lerp_color(DIM, TEXT, selected),
                    tab_header_a,
                    70.,
                );
                if interactive && !matches!(s.screen, Screen::Edit(_)) {
                    self.hit(box_rect, Action::Panel(panel));
                }
            }

            // Modern segmented pill tab bar with smooth sliding active indicator
            let bar = rect(
                ox + SETTINGS_PAD,
                oy + TAB_BAR_Y,
                SETTINGS_CONTENT_W,
                TAB_BAR_H,
            );
            rounded_a(
                bar,
                11.0,
                Color(0x000000, 0x151922),
                tab_header_a * if light { 0.07 } else { 0.30 },
            );
            rounded_stroke_a(
                bar,
                11.0,
                Color(0xffffff, 0x151922),
                tab_header_a * if light { 0.05 } else { 0.075 },
                1.0,
            );
            let pad = 3.0;
            let step = (SETTINGS_CONTENT_W - pad * 2.0) / 4.0;
            let mut tab_pos = a.tab_pos.value.clamp(0.0, 3.0);
            if let Some(other) = neighbor
                && other.state.panel == SettingsPanel::Rail
            {
                let end = other.anim.tab_pos.value;
                tab_pos = if s.panel == SettingsPanel::Rail {
                    tab_pos + (end - tab_pos) * progress
                } else {
                    end
                };
            }
            let tab_selected = weight(SettingsPanel::Rail);

            // Hover tint on inactive tabs
            for (i, hover) in a.tab_hover.iter().enumerate() {
                let active = tab_selected * (1.0 - (tab_pos - i as f64).abs()).clamp(0.0, 1.0);
                let hov = hover.value.clamp(0.0, 1.0) * (1.0 - active);
                if hov > 0.01 {
                    rounded_a(
                        rect(
                            bar.origin.x + pad + step * i as f64,
                            bar.origin.y + pad,
                            step,
                            TAB_BAR_H - pad * 2.0,
                        ),
                        8.5,
                        Color(0xffffff, 0xffffff),
                        tab_header_a * hov * if light { 0.42 } else { 0.065 },
                    );
                }
            }

            // Sliding active pill
            let pill = rect(
                bar.origin.x + pad + step * tab_pos,
                bar.origin.y + pad,
                step,
                TAB_BAR_H - pad * 2.0,
            );
            if light {
                rounded_a(
                    rect(
                        pill.origin.x,
                        pill.origin.y + 0.75,
                        pill.size.width,
                        pill.size.height,
                    ),
                    8.5,
                    Color(0x151922, 0x151922),
                    tab_header_a * tab_selected * 0.08,
                );
                rounded_a(
                    pill,
                    8.5,
                    Color(0xffffff, 0xffffff),
                    tab_header_a * tab_selected * 0.96,
                );
                rounded_stroke_a(
                    pill,
                    8.5,
                    Color(0x151922, 0x151922),
                    tab_header_a * tab_selected * 0.09,
                    1.0,
                );
            } else {
                rounded_a(
                    pill,
                    8.5,
                    Color(0x343844, 0xffffff),
                    tab_header_a * tab_selected * 0.96,
                );
                rounded_stroke_a(
                    pill,
                    8.5,
                    Color(0xffffff, 0xffffff),
                    tab_header_a * tab_selected * 0.14,
                    1.0,
                );
            }

            let cy = bar.origin.y + TAB_BAR_H * 0.5;
            for (i, (title, action)) in [
                ("Rail", Action::Sidebar),
                ("Models", Action::Models),
                ("Costs", Action::Costs),
                ("Style", Action::Style),
            ]
            .into_iter()
            .enumerate()
            {
                let x = bar.origin.x + pad + step * i as f64;
                let active = tab_selected * (1.0 - (tab_pos - i as f64).abs()).clamp(0.0, 1.0);
                let hov = a.tab_hover[i].value.clamp(0.0, 1.0);
                let emphasis = active.max(hov * 0.45);
                let weight = if active > 0.5 { W_SEMIBOLD } else { W_MEDIUM };
                let label_w = measure_w(title, 12.0, weight);
                let group_w = 11.0 + 5.0 + label_w;
                let start_x = x + (step - group_w) * 0.5;
                let icon_col = lerp_color(lerp_color(MUTE, TEXT, hov * 0.5), ACCENT, active);
                tab_icon(i, start_x + 5.5, cy, icon_col, tab_header_a);
                text_w(
                    title,
                    start_x + 16.0,
                    cy,
                    12.0,
                    weight,
                    lerp_color(DIM, TEXT, emphasis),
                    tab_header_a,
                    0.0,
                    step - 18.0,
                    false,
                );
                if interactive && !matches!(s.screen, Screen::Edit(_)) {
                    self.hit(rect(x, bar.origin.y, step, TAB_BAR_H), action);
                }
            }
        }

        let edit_header_a = alpha * edit_t;
        if edit_header_a > 0.004 {
            let back = rect(
                ox + BACK_BTN_RECT.origin.x,
                oy + BACK_BTN_RECT.origin.y,
                BACK_BTN_RECT.size.width,
                BACK_BTN_RECT.size.height,
            );
            pill_btn_a(back, 8.0, a.back_hover.value, edit_header_a);
            let back_cy = back.origin.y + back.size.height * 0.5;
            let back_w = measure_w("Back", 12.0, W_MEDIUM);
            let back_start = back.origin.x + (back.size.width - (5.0 + 5.0 + back_w)) * 0.5;
            chevron_glyph(back_start + 2.5, back_cy, -1.0, 3.6, TEXT, edit_header_a);
            text_w(
                "Back",
                back_start + 10.0,
                back_cy,
                12.0,
                W_MEDIUM,
                TEXT,
                edit_header_a,
                0.0,
                40.0,
                false,
            );
            if interactive && matches!(s.screen, Screen::Edit(_)) {
                self.hit(back, Action::Cancel);
            }

            let edit_index = match a.settings_curr {
                Screen::Edit(i) => i,
                _ => match a.settings_prev {
                    Some(Screen::Edit(i)) => i,
                    _ => None,
                },
            };
            let model = edit_index.and_then(|i| s.db.models().get(i));
            card_a(
                rect(ox + SETTINGS_PAD, oy + 47.0, 30.0, 30.0),
                9.0,
                edit_header_a,
            );
            if let Some(m) = model {
                self.icons.draw(
                    &m.name,
                    ox + SETTINGS_PAD + 15.0,
                    oy + 62.0,
                    18.0,
                    edit_header_a,
                    s.db.settings.appearance.colored_icons,
                );
                let (title, agent) = m.display_labels();
                text_w(
                    &title,
                    ox + 56.0,
                    oy + 55.0,
                    14.5,
                    W_SEMIBOLD,
                    TEXT,
                    edit_header_a,
                    0.0,
                    320.0,
                    false,
                );
                let sub = if agent.is_empty() {
                    "Daily limits & pricing per 1M tokens"
                } else {
                    agent.as_str()
                };
                text_w(
                    sub,
                    ox + 56.0,
                    oy + 71.0,
                    11.0,
                    W_REGULAR,
                    DIM,
                    edit_header_a,
                    0.0,
                    320.0,
                    false,
                );
            } else {
                plus_glyph(ox + SETTINGS_PAD + 15.0, oy + 62.0, ACCENT, edit_header_a);
                text_w(
                    "Add model",
                    ox + 56.0,
                    oy + 55.0,
                    14.5,
                    W_SEMIBOLD,
                    TEXT,
                    edit_header_a,
                    0.0,
                    320.0,
                    false,
                );
                text_w(
                    "Configure daily limits & token pricing",
                    ox + 56.0,
                    oy + 71.0,
                    11.0,
                    W_REGULAR,
                    DIM,
                    edit_header_a,
                    0.0,
                    320.0,
                    false,
                );
            }
        }

        // Settings body: smooth crossfade + directional slide clipped cleanly between header & footer
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(rect(
            ox,
            oy + 84.0,
            anim::SETTINGS_WIDTH,
            FOOTER_DIVIDER_Y - 84.0,
        ));
        if offset.abs() > 0.01 && neighbor.is_some_and(swipe::Preview::paging) {
            // List gestures move only the rows, leaving headings, totals and pager anchored.
            self.paint_settings_body(s, a, update, s.screen, ox, oy, alpha, interactive);
        } else if offset.abs() > 0.01 {
            // Restore clicks on the incoming controls as the slide comes to rest.
            let ready = interactive && self.swipe.settling() && offset.abs() < 8.;
            self.paint_settings_body(s, a, update, s.screen, ox + offset, oy, alpha, ready);
            if let Some(other) = neighbor {
                let x = ox + offset - offset.signum() * anim::SETTINGS_WIDTH;
                self.paint_settings_body(
                    &other.state,
                    &other.anim,
                    update,
                    other.state.screen,
                    x,
                    oy,
                    alpha,
                    false,
                );
            }
        } else {
            let swap = a.settings_swap.value.clamp(0.0, 1.0);
            let dir = a.settings_slide_dir;
            if let Some(prev) = a.settings_prev
                && swap < 0.999
            {
                let out_a = smoothstep(0.40, 0.0, swap) * alpha;
                let dx = -dir * 8.0 * swap;
                self.paint_settings_body(s, a, update, prev, ox + dx, oy, out_a, false);
            }

            let in_t = if a.settings_prev.is_some() {
                smoothstep(0.30, 1.0, swap)
            } else {
                1.0
            };
            let in_a = in_t * alpha;
            let dx = if a.settings_prev.is_some() {
                dir * 8.0 * (1.0 - in_t)
            } else {
                0.0
            };
            self.paint_settings_body(
                s,
                a,
                update,
                a.settings_curr,
                ox + dx,
                oy,
                in_a,
                interactive,
            );
        }
        NSGraphicsContext::restoreGraphicsState_class();

        // Inline error banner above footer
        if !s.error.is_empty() {
            let err_r = rect(ox + SETTINGS_PAD, oy + 427.0, SETTINGS_CONTENT_W, 29.0);
            rounded_a(err_r, 8.5, RED, alpha * if light { 0.12 } else { 0.16 });
            rounded_stroke_a(err_r, 8.5, RED, alpha * 0.38, 1.0);
            text_w(
                &s.error,
                err_r.origin.x + 12.0,
                err_r.origin.y + 14.5,
                11.5,
                W_MEDIUM,
                RED,
                alpha,
                0.0,
                SETTINGS_CONTENT_W - 24.0,
                false,
            );
        }

        // Persistent footer bar: Cancel (secondary) + Save changes / Done (primary)
        inset_line_a(
            ox + SETTINGS_PAD,
            oy + FOOTER_DIVIDER_Y,
            SETTINGS_CONTENT_W,
            alpha,
        );

        let cancel_r = rect(
            ox + SETTINGS_PAD,
            oy + FOOTER_BTN_Y,
            CANCEL_BTN_W,
            FOOTER_BTN_H,
        );
        pill_btn_a(cancel_r, 10.0, a.cancel_hover.value, alpha);
        text_w(
            "Cancel",
            cancel_r.origin.x + CANCEL_BTN_W * 0.5,
            cancel_r.origin.y + FOOTER_BTN_H * 0.5,
            12.5,
            W_MEDIUM,
            lerp_color(DIM, TEXT, 0.6 + 0.4 * a.cancel_hover.value),
            alpha,
            0.5,
            CANCEL_BTN_W - 12.0,
            false,
        );
        if interactive {
            self.hit(cancel_r, Action::Cancel);
        }

        let save_r = rect(ox + SAVE_BTN_X, oy + FOOTER_BTN_Y, SAVE_BTN_W, FOOTER_BTN_H);
        let btn_col = lerp_color(
            Color(0xf2f4f8, 0x1a202c),
            Color(0xffffff, 0x090d14),
            a.save_hover.value,
        );
        rounded_a(save_r, 10.0, btn_col, alpha);
        let save_cy = save_r.origin.y + FOOTER_BTN_H * 0.5;
        let save_fg = Color(0x141519, 0xffffff);
        if tab_header_a > 0.004 {
            text_w(
                "Save changes",
                save_r.origin.x + SAVE_BTN_W * 0.5,
                save_cy,
                13.0,
                W_SEMIBOLD,
                save_fg,
                tab_header_a,
                0.5,
                SAVE_BTN_W - 16.0,
                false,
            );
        }
        if edit_header_a > 0.004 {
            text_w(
                "Done",
                save_r.origin.x + SAVE_BTN_W * 0.5,
                save_cy,
                13.0,
                W_SEMIBOLD,
                save_fg,
                edit_header_a,
                0.5,
                SAVE_BTN_W - 16.0,
                false,
            );
        }
        if interactive {
            self.hit(save_r, Action::Save);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_settings_body(
        &mut self,
        s: &State,
        a: &Anim,
        update: &UpdateState,
        screen: Screen,
        ox: f64,
        oy: f64,
        alpha: f64,
        interactive: bool,
    ) {
        if alpha <= 0.004 {
            return;
        }
        let prefs = s.db.settings;
        let light = is_light();
        if screen == Screen::Sidebar {
            match s.panel {
                SettingsPanel::Desktop => {
                    return self.desktop_controls(s, ox, oy, alpha, interactive);
                }
                SettingsPanel::Insights => {
                    return self.history_chart(s, ox, oy, alpha, interactive);
                }
                SettingsPanel::Rail => {}
            }
        }
        match screen {
            Screen::Style => {
                let style = prefs.appearance;
                card_a(
                    rect(ox + SETTINGS_PAD, oy + 94., SETTINGS_CONTENT_W, 130.),
                    13.,
                    alpha,
                );
                text_w(
                    "Layout",
                    ox + 30.,
                    oy + 109.,
                    11.5,
                    W_MEDIUM,
                    DIM,
                    alpha,
                    0.,
                    200.,
                    false,
                );
                self.layout_picker(rect(ox + 26., oy + 120., 344., 56.), a, alpha, interactive);
                inset_line_a(ox + 30., oy + 182., 336., alpha);
                // Keep the sample marks in sync with the switch, even on an empty rail.
                let icons = rect(
                    ox + ICON_STYLE_RECT.origin.x,
                    oy + ICON_STYLE_RECT.origin.y,
                    ICON_STYLE_RECT.size.width,
                    ICON_STYLE_RECT.size.height,
                );
                let cy = icons.origin.y + icons.size.height * 0.5;
                row_hover_a(icons, 13.0, a.icons_hover.value, alpha);
                text_w(
                    "Colored model icons",
                    ox + 30.,
                    cy,
                    12.5,
                    W_MEDIUM,
                    TEXT,
                    alpha,
                    0.,
                    196.,
                    false,
                );
                let t = a.colored_icons_t.value.clamp(0., 1.);
                for (i, name) in ["Claude", "OpenAI", "Gemini"].iter().enumerate() {
                    let x = ox + 254. + i as f64 * 26.;
                    self.icons.draw(name, x, cy, 18., alpha * (1. - t), false);
                    self.icons.draw(name, x, cy, 18., alpha * t, true);
                }
                toggle_switch(ox + 332., cy - 10., t, alpha);
                if interactive {
                    self.hit(icons, Action::ColoredIcons);
                }

                card_a(
                    rect(ox + SETTINGS_PAD, oy + 234., SETTINGS_CONTENT_W, 166.),
                    13.,
                    alpha,
                );
                for (label, options, row, cy) in [
                    ("Appearance", &["System", "Light", "Dark"][..], 4, 255.),
                    ("Surface", &["Glass", "Solid"][..], 3, 289.),
                ] {
                    text_w(
                        label,
                        ox + 30.,
                        oy + cy,
                        12.5,
                        W_MEDIUM,
                        TEXT,
                        alpha,
                        0.,
                        94.,
                        false,
                    );
                    self.segmented(
                        rect(ox + 126., oy + cy - 13., 242., 26.),
                        options,
                        a.seg_pos[row].value,
                        11.5,
                        alpha,
                        interactive,
                        |i| Action::Select(row, i),
                    );
                }
                inset_line_a(ox + 30., oy + 310., 336., alpha);
                for (slider, title, value, y) in [
                    (
                        Slider::Transparency,
                        "Transparency",
                        style.transparency,
                        325.,
                    ),
                    (Slider::Blur, "Glass blur", style.blur, 367.),
                ] {
                    let value = value.min(slider.limit());
                    let f = f64::from(value) / f64::from(slider.limit());
                    let opacity = if style.glass { alpha } else { alpha * 0.40 };
                    text_w(
                        title,
                        ox + 30.0,
                        oy + y,
                        12.5,
                        W_MEDIUM,
                        TEXT,
                        opacity,
                        0.0,
                        220.0,
                        false,
                    );
                    // Tabular percentage badge
                    let badge = rect(ox + 320.0, oy + y - 10.5, 46.0, 21.0);
                    rounded_a(
                        badge,
                        6.5,
                        Color(0xffffff, 0x151922),
                        opacity * if light { 0.06 } else { 0.08 },
                    );
                    text_w(
                        &format!("{value}%"),
                        badge.origin.x + 23.0,
                        oy + y,
                        11.5,
                        W_MEDIUM,
                        TEXT,
                        opacity,
                        0.5,
                        42.0,
                        true,
                    );
                    let x = ox + Slider::INSET;
                    let cy = oy + y + 19.0;
                    rounded_a(
                        rect(x, cy - 2.5, Slider::LENGTH, 5.0),
                        2.5,
                        Color(0xffffff, 0x151922),
                        opacity * 0.14,
                    );
                    if f > 0.0 {
                        gradient_pill_a(
                            rect(x, cy - 2.5, (Slider::LENGTH * f).max(5.0), 5.0),
                            2.5,
                            SLIDER_START,
                            SLIDER_END,
                            opacity,
                        );
                    }
                    let thumb_x = x + Slider::LENGTH * f;
                    circle_a(
                        thumb_x,
                        cy + 0.75,
                        8.8,
                        Color(0x000000, 0x151922),
                        opacity * if light { 0.16 } else { 0.30 },
                    );
                    circle_a(thumb_x, cy, 8.0, Color(0xffffff, 0xffffff), opacity);
                    rounded_stroke_a(
                        rect(thumb_x - 8.0, cy - 8.0, 16.0, 16.0),
                        8.0,
                        Color(0x151922, 0x151922),
                        opacity * if light { 0.14 } else { 0.18 },
                        1.0,
                    );
                    if interactive && style.glass {
                        self.hit(
                            rect(ox + 20.0, cy - 16.0, 356.0, 32.0),
                            Action::Slide(slider),
                        );
                    }
                }

                let hint = if NSWorkspace::sharedWorkspace()
                    .accessibilityDisplayShouldReduceTransparency()
                {
                    "Reduce Transparency is enabled in macOS."
                } else if !style.glass {
                    "Switch to Glass to adjust transparency and blur."
                } else {
                    "Glass applies to the orb, rail, cards and settings."
                };
                text_w(
                    hint,
                    ox + anim::SETTINGS_WIDTH * 0.5,
                    oy + 413.0,
                    11.5,
                    W_REGULAR,
                    DIM,
                    alpha,
                    0.5,
                    356.0,
                    false,
                );

                // A save error takes the place of Restore defaults.
                if !s.error.is_empty() {
                    return;
                }
                let reset = rect(
                    ox + RESET_STYLE_RECT.origin.x,
                    oy + RESET_STYLE_RECT.origin.y,
                    RESET_STYLE_RECT.size.width,
                    RESET_STYLE_RECT.size.height,
                );
                pill_btn_a(reset, 16.0, a.reset_hover.value, alpha);
                text_w(
                    "Restore defaults",
                    reset.origin.x + reset.size.width * 0.5,
                    reset.origin.y + reset.size.height * 0.5,
                    12.0,
                    W_MEDIUM,
                    TEXT,
                    alpha,
                    0.5,
                    140.0,
                    false,
                );
                if interactive {
                    self.hit(reset, Action::ResetStyle);
                }
            }
            Screen::Sidebar => {
                let cur = prefs.currency();
                let money_seg = if prefs.minimal {
                    "Cost".into()
                } else {
                    format!("{} and %", cur.symbol().trim())
                };

                // Card 1: Display & Period
                card_a(
                    rect(ox + SETTINGS_PAD, oy + 94.0, SETTINGS_CONTENT_W, 124.0),
                    13.0,
                    alpha,
                );
                text_w(
                    "Show on rail",
                    ox + 30.0,
                    oy + 110.0,
                    11.5,
                    W_MEDIUM,
                    DIM,
                    alpha,
                    0.0,
                    200.0,
                    false,
                );
                self.segmented(
                    rect(ox + 28.0, oy + 121.0, 340.0, 28.0),
                    &["% or tokens", &money_seg, "Tokens"],
                    a.seg_pos[0].value,
                    12.0,
                    alpha,
                    interactive,
                    |i| Action::Select(0, i),
                );
                inset_line_a(ox + 30.0, oy + 157.0, 336.0, alpha);
                text_w(
                    "Time period",
                    ox + 30.0,
                    oy + 171.0,
                    11.5,
                    W_MEDIUM,
                    DIM,
                    alpha,
                    0.0,
                    200.0,
                    false,
                );
                self.segmented(
                    rect(ox + 28.0, oy + 182.0, 340.0, 28.0),
                    &["Today", "7 days", "30 days"],
                    a.seg_pos[2].value,
                    12.0,
                    alpha,
                    interactive,
                    |i| Action::Select(2, i),
                );

                // Card 2: Data and currency
                card_a(
                    rect(
                        ox + SETTINGS_PAD,
                        oy + PREF_CARD_Y,
                        SETTINGS_CONTENT_W,
                        PREF_ROW_H * 4.0,
                    ),
                    13.0,
                    alpha,
                );
                for row in 1..4 {
                    inset_line_a(
                        ox + 30.0,
                        oy + PREF_CARD_Y + row as f64 * PREF_ROW_H,
                        336.0,
                        alpha,
                    );
                }

                let capture_hint = if s.db.live.iter().any(|m| m.imported) {
                    if prefs.auto_capture {
                        "Usage helper + local logs".into()
                    } else {
                        "Usage helper only".into()
                    }
                } else if s.active_agents > 0 {
                    let noun = if s.active_agents == 1 {
                        "source"
                    } else {
                        "sources"
                    };
                    if prefs.auto_capture {
                        format!("Watching {} local {noun}", s.active_agents)
                    } else {
                        format!("{} local {noun} detected", s.active_agents)
                    }
                } else {
                    "Claude, Codex, Gemini, OpenCode…".to_string()
                };

                for (row_idx, title, hint, hover, t, action) in [
                    (
                        0,
                        "Hover details",
                        "Token breakdown & 7-day trend",
                        a.verbose_hover.value,
                        a.verbose_t.value,
                        Action::Verbose,
                    ),
                    (
                        2,
                        "Auto-capture",
                        capture_hint.as_str(),
                        a.capture_hover.value,
                        a.auto_capture_t.value,
                        Action::AutoCapture,
                    ),
                ] {
                    let r = pref_row_rect(row_idx);
                    let area = rect(
                        ox + r.origin.x,
                        oy + r.origin.y,
                        r.size.width,
                        r.size.height,
                    );
                    let hi = rect(
                        area.origin.x + 3.0,
                        area.origin.y + 2.0,
                        area.size.width - 6.0,
                        area.size.height - 4.0,
                    );
                    row_hover_a(hi, 9.0, hover, alpha);
                    let cy = area.origin.y + area.size.height * 0.5;
                    text_w(
                        title,
                        ox + 30.0,
                        cy - 6.5,
                        12.5,
                        W_MEDIUM,
                        TEXT,
                        alpha,
                        0.0,
                        270.0,
                        false,
                    );
                    text_w(
                        hint,
                        ox + 30.0,
                        cy + 7.5,
                        10.5,
                        W_REGULAR,
                        MUTE,
                        alpha,
                        0.0,
                        276.0,
                        false,
                    );
                    toggle_switch(ox + 332.0, cy - 10.0, t, alpha);
                    if interactive {
                        self.hit(area, action);
                    }
                }

                // Row 1: Usage source with inline Live | Manual segmented pill
                {
                    let r = pref_row_rect(1);
                    let cy = oy + r.origin.y + r.size.height * 0.5;
                    text_w(
                        "Usage source",
                        ox + 30.0,
                        cy - 6.5,
                        12.5,
                        W_MEDIUM,
                        TEXT,
                        alpha,
                        0.0,
                        196.0,
                        false,
                    );
                    text_w(
                        if prefs.source == Source::Live {
                            "Automatic local agent feeds"
                        } else {
                            "Manual usage & spend entries"
                        },
                        ox + 30.0,
                        cy + 7.5,
                        10.5,
                        W_REGULAR,
                        MUTE,
                        alpha,
                        0.0,
                        204.0,
                        false,
                    );
                    self.segmented(
                        rect(ox + 244.0, cy - 13.0, 124.0, 26.0),
                        &["Live", "Manual"],
                        a.seg_pos[1].value,
                        11.5,
                        alpha,
                        interactive,
                        |i| Action::Select(1, i),
                    );
                }

                // Row 3: Currency picker dropdown pill
                {
                    let r = pref_row_rect(3);
                    let area = rect(
                        ox + r.origin.x,
                        oy + r.origin.y,
                        r.size.width,
                        r.size.height,
                    );
                    let cur_hov = a.currency_hover.value.clamp(0.0, 1.0);
                    let hi = rect(
                        area.origin.x + 3.0,
                        area.origin.y + 2.0,
                        area.size.width - 6.0,
                        area.size.height - 4.0,
                    );
                    row_hover_a(hi, 9.0, cur_hov, alpha);
                    let cy = area.origin.y + area.size.height * 0.5;
                    text_w(
                        "Currency",
                        ox + 30.0,
                        cy,
                        12.5,
                        W_MEDIUM,
                        TEXT,
                        alpha,
                        0.0,
                        160.0,
                        false,
                    );
                    let pill = rect(ox + 276.0, cy - 12.5, 92.0, 25.0);
                    pill_btn_a(pill, 7.5, cur_hov, alpha);
                    text_w(
                        &format!("{} {}", cur.symbol().trim(), cur.code()),
                        pill.origin.x + 11.0,
                        cy,
                        11.5,
                        W_MEDIUM,
                        TEXT,
                        alpha,
                        0.0,
                        60.0,
                        true,
                    );
                    down_chevron_glyph(pill.origin.x + 78.0, cy, DIM, alpha);
                    if interactive {
                        self.hit(area, Action::Currency);
                    }
                }

                // Bottom utility strip: Update status pill + Quit button
                if s.error.is_empty() {
                    let upd_hov = a.update_hover.value.clamp(0.0, 1.0);
                    let upd_r = rect(
                        ox + UPDATE_PILL_RECT.origin.x,
                        oy + UPDATE_PILL_RECT.origin.y,
                        UPDATE_PILL_RECT.size.width,
                        UPDATE_PILL_RECT.size.height,
                    );
                    let upd_cy = upd_r.origin.y + upd_r.size.height * 0.5;
                    let ver = Version::current();
                    match update {
                        UpdateState::Available(rel) => {
                            let bg = lerp_color(
                                Color(0x0f2520, 0xd8f5ec),
                                Color(0x163830, 0xbdecd9),
                                upd_hov,
                            );
                            rounded_a(upd_r, 9.0, bg, alpha);
                            rounded_stroke_a(upd_r, 9.0, MINT, alpha * 0.35, 1.0);
                            text_w(
                                "Update ready",
                                upd_r.origin.x + 11.0,
                                upd_cy,
                                11.5,
                                W_SEMIBOLD,
                                MINT,
                                alpha,
                                0.0,
                                110.0,
                                false,
                            );
                            text_w(
                                &format!("Install {} ↓", rel.tag),
                                upd_r.origin.x + upd_r.size.width - 11.0,
                                upd_cy,
                                11.5,
                                W_MEDIUM,
                                TEXT,
                                alpha,
                                1.0,
                                130.0,
                                false,
                            );
                        }
                        UpdateState::Installing(msg) => {
                            pill_btn_a(upd_r, 9.0, 0.0, alpha);
                            text_w(
                                msg,
                                upd_r.origin.x + upd_r.size.width * 0.5,
                                upd_cy,
                                11.5,
                                W_MEDIUM,
                                MINT,
                                alpha,
                                0.5,
                                upd_r.size.width - 16.0,
                                false,
                            );
                        }
                        UpdateState::ReadyToRelaunch(_) => {
                            rounded_a(upd_r, 9.0, Color(0x0f2520, 0xd8f5ec), alpha);
                            text_w(
                                "Relaunching…",
                                upd_r.origin.x + upd_r.size.width * 0.5,
                                upd_cy,
                                11.5,
                                W_MEDIUM,
                                MINT,
                                alpha,
                                0.5,
                                upd_r.size.width - 16.0,
                                false,
                            );
                        }
                        UpdateState::Checking => {
                            pill_btn_a(upd_r, 9.0, 0.0, alpha);
                            text_w(
                                &format!("v{ver}"),
                                upd_r.origin.x + 11.0,
                                upd_cy,
                                11.0,
                                W_MEDIUM,
                                MUTE,
                                alpha,
                                0.0,
                                70.0,
                                true,
                            );
                            text_w(
                                "Checking…",
                                upd_r.origin.x + upd_r.size.width - 11.0,
                                upd_cy,
                                11.0,
                                W_REGULAR,
                                DIM,
                                alpha,
                                1.0,
                                140.0,
                                false,
                            );
                        }
                        UpdateState::UpToDate => {
                            pill_btn_a(upd_r, 9.0, upd_hov, alpha);
                            text_w(
                                &format!("v{ver} · Up to date"),
                                upd_r.origin.x + 11.0,
                                upd_cy,
                                11.0,
                                W_REGULAR,
                                MUTE,
                                alpha,
                                0.0,
                                170.0,
                                true,
                            );
                            text_w(
                                "Check",
                                upd_r.origin.x + upd_r.size.width - 11.0,
                                upd_cy,
                                11.0,
                                W_MEDIUM,
                                lerp_color(DIM, TEXT, upd_hov),
                                alpha,
                                1.0,
                                70.0,
                                false,
                            );
                        }
                        UpdateState::Idle => {
                            pill_btn_a(upd_r, 9.0, upd_hov, alpha);
                            text_w(
                                &format!("v{ver}"),
                                upd_r.origin.x + 11.0,
                                upd_cy,
                                11.0,
                                W_MEDIUM,
                                MUTE,
                                alpha,
                                0.0,
                                70.0,
                                true,
                            );
                            text_w(
                                "Check for updates",
                                upd_r.origin.x + upd_r.size.width - 11.0,
                                upd_cy,
                                11.0,
                                W_MEDIUM,
                                lerp_color(DIM, TEXT, upd_hov),
                                alpha,
                                1.0,
                                156.0,
                                false,
                            );
                        }
                        UpdateState::Failed(err) => {
                            pill_btn_a(upd_r, 9.0, upd_hov, alpha);
                            text_w(
                                err,
                                upd_r.origin.x + 11.0,
                                upd_cy,
                                11.0,
                                W_REGULAR,
                                RED,
                                alpha,
                                0.0,
                                196.0,
                                false,
                            );
                            text_w(
                                "Retry",
                                upd_r.origin.x + upd_r.size.width - 11.0,
                                upd_cy,
                                11.0,
                                W_MEDIUM,
                                TEXT,
                                alpha,
                                1.0,
                                46.0,
                                false,
                            );
                        }
                    }
                    if interactive {
                        self.hit(upd_r, Action::Update);
                    }

                    // Quit button — separated cleanly with subtle destructive hover feedback
                    let q_hov = a.quit_hover.value.clamp(0.0, 1.0);
                    let quit_r = rect(
                        ox + QUIT_BTN_RECT.origin.x,
                        oy + QUIT_BTN_RECT.origin.y,
                        QUIT_BTN_RECT.size.width,
                        QUIT_BTN_RECT.size.height,
                    );
                    if q_hov > 0.01 {
                        rounded_a(
                            quit_r,
                            9.0,
                            RED,
                            alpha * q_hov * if light { 0.12 } else { 0.18 },
                        );
                        rounded_stroke_a(quit_r, 9.0, RED, alpha * q_hov * 0.42, 1.0);
                    } else {
                        pill_btn_a(quit_r, 9.0, 0.0, alpha);
                    }
                    text_w(
                        "Quit",
                        quit_r.origin.x + quit_r.size.width * 0.5,
                        quit_r.origin.y + quit_r.size.height * 0.5,
                        11.5,
                        W_MEDIUM,
                        lerp_color(DIM, RED, q_hov),
                        alpha,
                        0.5,
                        quit_r.size.width - 12.0,
                        false,
                    );
                    if interactive {
                        self.hit(quit_r, Action::Quit);
                    }
                }
            }
            Screen::Models => self.paint_models(s, a, ox, oy, alpha, interactive),
            Screen::Costs => self.paint_costs(s, a, ox, oy, alpha, interactive),
            Screen::Edit(index) => {
                let safe_index = index.filter(|&i| i < s.db.models().len());
                let manual = prefs.source == Source::Manual;
                let has_name = safe_index.is_none();
                let layout = edit_layout(has_name, manual);
                let labels = s.editor(safe_index);

                let draw_card = |r: NSRect| {
                    card_a(
                        rect(
                            ox + r.origin.x,
                            oy + r.origin.y,
                            r.size.width,
                            r.size.height,
                        ),
                        12.0,
                        alpha,
                    );
                };
                draw_card(layout.card1);
                draw_card(layout.card2);
                if let Some(c3) = layout.card3 {
                    draw_card(c3);
                }
                if has_name {
                    inset_line_a(ox + 30.0, oy + 137.0, 336.0, alpha);
                }
                text_w(
                    if safe_index.is_some_and(|i| s.db.models()[i].quote().is_some()) {
                        "API estimate · Auto rates per 1M"
                    } else {
                        "Rates per 1M tokens"
                    },
                    ox + 30.0,
                    oy + layout.card2.origin.y + 13.0,
                    11.0,
                    W_SEMIBOLD,
                    DIM,
                    alpha,
                    0.0,
                    220.0,
                    false,
                );
                if let Some(c3) = layout.card3 {
                    text_w(
                        "Today's usage",
                        ox + 30.0,
                        oy + c3.origin.y + 13.0,
                        11.0,
                        W_SEMIBOLD,
                        DIM,
                        alpha,
                        0.0,
                        220.0,
                        false,
                    );
                }

                // Shortened field headings inside grouped cards
                for ((label, _), well) in labels.iter().zip(&layout.fields) {
                    let short = match *label {
                        "Input / 1M" => "Input",
                        "Output / 1M" => "Output",
                        "Cache read / 1M" => "Cache read",
                        "Cache write / 1M" => "Cache write",
                        "Input today" => "Input",
                        "Output today" => "Output",
                        "Extra spend today" => "Extra spend",
                        other => other,
                    };
                    let wr = rect(
                        ox + well.origin.x,
                        oy + well.origin.y,
                        well.size.width,
                        well.size.height,
                    );
                    text_w(
                        short,
                        wr.origin.x + 2.0,
                        wr.origin.y - 9.0,
                        10.5,
                        W_MEDIUM,
                        DIM,
                        alpha,
                        0.0,
                        wr.size.width - 2.0,
                        false,
                    );
                    rounded_a(
                        wr,
                        6.5,
                        Color(0x000000, 0xffffff),
                        alpha * if light { 0.88 } else { 0.30 },
                    );
                    rounded_stroke_a(
                        wr,
                        6.5,
                        Color(0xffffff, 0x151922),
                        alpha * if light { 0.14 } else { 0.12 },
                        1.0,
                    );
                }

                if let Some(rm) = layout.remove_rect {
                    let r = rect(
                        ox + rm.origin.x,
                        oy + rm.origin.y,
                        rm.size.width,
                        rm.size.height,
                    );
                    let hov = a.remove_hover.value.clamp(0.0, 1.0);
                    if s.confirm {
                        rounded_a(r, 9.0, RED, alpha * (0.86 + 0.14 * hov));
                        text_w(
                            "Click again to remove",
                            r.origin.x + r.size.width * 0.5,
                            r.origin.y + r.size.height * 0.5,
                            12.0,
                            W_SEMIBOLD,
                            Color(0xffffff, 0xffffff),
                            alpha,
                            0.5,
                            r.size.width - 14.0,
                            false,
                        );
                    } else {
                        rounded_a(
                            r,
                            9.0,
                            RED,
                            alpha
                                * if light {
                                    0.08 + 0.08 * hov
                                } else {
                                    0.12 + 0.10 * hov
                                },
                        );
                        rounded_stroke_a(r, 9.0, RED, alpha * (0.28 + 0.22 * hov), 1.0);
                        text_w(
                            "Remove model",
                            r.origin.x + r.size.width * 0.5,
                            r.origin.y + r.size.height * 0.5,
                            12.0,
                            W_MEDIUM,
                            RED,
                            alpha,
                            0.5,
                            r.size.width - 14.0,
                            false,
                        );
                    }
                    if interactive {
                        self.hit(r, Action::Remove);
                    }
                }
                if s.error.is_empty() {
                    text_w(
                        if safe_index.is_some_and(|i| s.db.models()[i].auto_price.is_some()) {
                            "Edit to override prices. Set all four to 0 for auto."
                        } else {
                            "Set spend limit to 0 to use the daily token limit."
                        },
                        ox + 18.0,
                        oy + layout.hint_y,
                        11.0,
                        W_REGULAR,
                        MUTE,
                        alpha,
                        0.0,
                        358.0,
                        false,
                    );
                }
            }
            Screen::Dot | Screen::Rail => {}
        }
    }

    fn paint_models(
        &mut self,
        s: &State,
        a: &Anim,
        ox: f64,
        oy: f64,
        alpha: f64,
        interactive: bool,
    ) {
        let models = s.db.models();
        let shown = s.rail_visible().count();

        if s.db.settings.source == Source::Live && !s.db.cursor_models.is_empty() {
            self.segmented(
                rect(ox + SETTINGS_PAD, oy + 95., 178., 28.),
                &["Tracked", &format!("Cursor · {}", s.db.cursor_models.len())],
                f64::from(s.browsing_cursor()),
                11.5,
                alpha,
                interactive,
                |i| Action::CursorFilter(i == 1),
            );
        } else {
            text_w(
                "Rail visibility",
                ox + 18.,
                oy + 109.,
                12.5,
                W_SEMIBOLD,
                TEXT,
                alpha,
                0.,
                140.,
                false,
            );
        }
        for slot in 0..MAX_RAIL {
            let dot_x = ox + 210.0 + slot as f64 * 8.0;
            let filled = slot < shown;
            let col = if filled {
                meter_color(slot as f64 / (MAX_RAIL - 1) as f64)
            } else {
                GUIDE
            };
            circle_a(
                dot_x,
                oy + 109.0,
                if filled { 2.5 } else { 1.9 },
                col,
                alpha * if filled { 0.95 } else { 0.34 },
            );
        }
        text_w(
            &format!("{shown}/{MAX_RAIL}"),
            ox + 298.0,
            oy + 109.0,
            11.5,
            W_MEDIUM,
            DIM,
            alpha,
            1.0,
            34.0,
            true,
        );

        let add_r = rect(
            ox + ADD_BTN_MODELS.origin.x,
            oy + ADD_BTN_MODELS.origin.y,
            ADD_BTN_MODELS.size.width,
            ADD_BTN_MODELS.size.height,
        );
        pill_btn_a(add_r, 8.0, a.add_hover.value, alpha);
        let add_cy = add_r.origin.y + add_r.size.height * 0.5;
        let add_w = measure_w("Add", 12.0, W_MEDIUM);
        let add_start = add_r.origin.x + (add_r.size.width - (8.0 + 5.0 + add_w)) * 0.5;
        plus_glyph(add_start + 4.0, add_cy, ACCENT, alpha);
        text_w(
            "Add",
            add_start + 13.0,
            add_cy,
            12.0,
            W_MEDIUM,
            TEXT,
            alpha,
            0.0,
            40.0,
            false,
        );
        if interactive {
            self.hit(add_r, Action::Edit(None));
        }

        // Grouped models card
        let card = rect(
            ox + SETTINGS_PAD,
            oy + 130.0,
            SETTINGS_CONTENT_W,
            MODEL_ROW_HEIGHT * COSTS_PER_PAGE as f64,
        );
        card_a(card, 13.0, alpha);

        if models.is_empty() && !s.browsing_cursor() {
            text_w(
                "No models tracked yet",
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 240.0,
                14.5,
                W_SEMIBOLD,
                TEXT,
                alpha,
                0.5,
                320.0,
                false,
            );
            text_w(
                "Use Claude, Codex or Gemini, or click + Add above.",
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 264.0,
                12.0,
                W_REGULAR,
                DIM,
                alpha,
                0.5,
                320.0,
                false,
            );
            return;
        }

        self.paint_pages(s, a, ox, oy, alpha, interactive, card, Self::model_rows);

        if s.costs_pages() > 1 && s.error.is_empty() {
            self.pager(
                s,
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 422.0,
                136.0,
                alpha,
                interactive,
            );
            let hint = if s.browsing_cursor() {
                if s.db.settings.group_quotas {
                    "Shared ring · Change grouping in Desktop for separate icons."
                } else {
                    "Swipe for more · Turn on a model to show it on the rail."
                }
            } else if s.visible().any(|i| models[i].antigravity_model().is_some()) {
                "Swipe for more · Antigravity modes share a row per model."
            } else {
                "Swipe for more · hidden models still count toward totals."
            };
            text_w(
                hint,
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 448.0,
                10.5,
                W_REGULAR,
                MUTE,
                alpha,
                0.5,
                356.0,
                false,
            );
        } else if s.error.is_empty() {
            let hint = if s.browsing_cursor() {
                "Turn on a model to show it on the rail."
            } else if s.visible().any(|i| models[i].antigravity_model().is_some()) {
                "Shown Antigravity modes share one row per model."
            } else if shown == MAX_RAIL && models.len() > MAX_RAIL {
                "Hide a model to make room for another on the rail."
            } else {
                "Toggle switches to curate your rail · click sliders to edit."
            };
            text_w(
                hint,
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 424.0,
                11.0,
                W_REGULAR,
                DIM,
                alpha,
                0.5,
                356.0,
                false,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_pages(
        &mut self,
        s: &State,
        a: &Anim,
        ox: f64,
        oy: f64,
        alpha: f64,
        interactive: bool,
        clip: NSRect,
        draw: fn(&mut Self, &State, &Anim, f64, f64, f64, bool),
    ) {
        let (offset, other) = self.swipe.visuals();
        let Some(other) = other.filter(|p| p.paging() && offset.abs() > 0.01) else {
            return draw(self, s, a, ox, oy, alpha, interactive);
        };
        NSGraphicsContext::saveGraphicsState_class();
        NSBezierPath::clipRect(clip);
        let ready = interactive && self.swipe.settling() && offset.abs() < 8.;
        draw(self, s, a, ox + offset, oy, alpha, ready);
        let x = ox + offset - offset.signum() * anim::SETTINGS_WIDTH;
        draw(self, &other.state, &other.anim, x, oy, alpha, false);
        NSGraphicsContext::restoreGraphicsState_class();
    }

    fn model_rows(&mut self, s: &State, a: &Anim, ox: f64, oy: f64, alpha: f64, interactive: bool) {
        let light = is_light();
        let page = a.page_swap.value.clamp(0.0, 1.0);
        let opacity = alpha * smoothstep(0.0, 1.0, page);
        let x = ox + a.page_dir * 8.0 * (1.0 - page);
        let count = s.visible().len();
        for (slot, i) in s.visible().enumerate() {
            let (m, tracked) = s.listed(i);
            let y = oy + model_row_y(slot);
            if slot > 0 {
                inset_line_a(ox + 30.0, y - MODEL_ROW_HEIGHT * 0.5, 336.0, opacity);
            }
            let row_top = y - MODEL_ROW_HEIGHT * 0.5;
            let hi = rect(
                ox + SETTINGS_PAD + 3.0,
                row_top + 3.0,
                SETTINGS_CONTENT_W - 6.0,
                MODEL_ROW_HEIGHT - 6.0,
            );
            let hover = a.cost_row_hover[slot].value.clamp(0.0, 1.0);
            row_hover_a(hi, 9.5, hover, opacity);

            // Icon inside soft rounded badge
            let badge_r = rect(x + 28.0, y - 15.0, 30.0, 30.0);
            rounded_a(
                badge_r,
                9.0,
                Color(0xffffff, 0x151922),
                opacity * if light { 0.055 } else { 0.075 },
            );
            self.icons.draw(
                &m.name,
                x + 43.0,
                y,
                18.0,
                opacity,
                s.db.settings.appearance.colored_icons,
            );

            let (name, agent) = m.display_labels();
            let sub = if tracked.is_some_and(|index| {
                crate::model::rail_overflow(s.db.models(), s.db.settings.group_quotas, index)
            }) {
                "Selection saved · Rail full".to_string()
            } else if s.browsing_cursor() {
                if tracked.is_none() {
                    "Cursor · Available".to_string()
                } else if m.days.is_empty() {
                    "Cursor · Tracking".to_string()
                } else {
                    let count = m.summary(s.day, Period::Month).headline();
                    format!("Cursor · {} new tokens · 30d", compact(count))
                }
            } else if !agent.is_empty() {
                agent
            } else if m.daily > 0.0 {
                format!("{}/day limit", s.db.settings.money(m.daily))
            } else if m.token_cap > 0 {
                format!("{} token cap", compact(m.token_cap))
            } else {
                "Custom model".into()
            };
            text_w(
                &name,
                x + 68.0,
                y - 7.5,
                13.0,
                W_MEDIUM,
                TEXT,
                opacity,
                0.0,
                214.0,
                false,
            );
            text_w(
                &sub,
                x + 68.0,
                y + 8.5,
                11.0,
                W_REGULAR,
                DIM,
                opacity,
                0.0,
                214.0,
                false,
            );

            // A catalog suggestion has no saved rates or limits yet.
            if let Some(index) = tracked {
                let edit_hov = a.model_edit_hover[slot].value.clamp(0.0, 1.0);
                let edit_cx = x + 307.0;
                circle_a(
                    edit_cx,
                    y,
                    12.5,
                    Color(0xffffff, 0x151922),
                    opacity * (0.04 + 0.10 * edit_hov) * (0.45 + 0.55 * hover),
                );
                edit_glyph(
                    edit_cx,
                    y,
                    lerp_color(MUTE, TEXT, edit_hov.max(hover * 0.4)),
                    opacity * (0.55 + 0.45 * hover.max(edit_hov)),
                );

                if interactive {
                    self.hit(
                        rect(ox + 291., row_top, 32., MODEL_ROW_HEIGHT),
                        Action::Edit(Some(index)),
                    );
                }
            }
            // Visibility switch
            let state = a.row_enabled[slot].value;
            toggle_switch(x + 332.0, y - 10.0, state, opacity);

            if interactive {
                if tracked.is_some() {
                    self.hit(
                        rect(ox + SETTINGS_PAD, row_top, 275., MODEL_ROW_HEIGHT),
                        Action::ToggleModel(i),
                    );
                    self.hit(
                        rect(ox + 323., row_top, 57., MODEL_ROW_HEIGHT),
                        Action::ToggleModel(i),
                    );
                } else {
                    self.hit(
                        rect(
                            ox + SETTINGS_PAD,
                            row_top,
                            SETTINGS_CONTENT_W,
                            MODEL_ROW_HEIGHT,
                        ),
                        Action::ToggleModel(i),
                    );
                }
            }
        }
        // Subtle empty slot rhythm when fewer than 5 rows on last page
        if count < COSTS_PER_PAGE && s.costs_pages() > 1 {
            inset_line_a(
                ox + 30.0,
                oy + 130.0 + count as f64 * MODEL_ROW_HEIGHT,
                336.0,
                opacity * 0.5,
            );
        }
    }

    fn cost_columns(ox: f64) -> ([f64; 3], [f64; 3]) {
        ([ox + 234., ox + 314., ox + 370.], [50., 74., 52.])
    }

    fn cost_rows(&mut self, s: &State, a: &Anim, ox: f64, oy: f64, alpha: f64, interactive: bool) {
        let prefs = s.db.settings;
        let models = s.db.models();
        let detail_t = a.detail_t.value.clamp(0., 1.);
        let summary_a = alpha * (1. - detail_t);
        let detail_a = alpha * detail_t;
        let (columns, col_widths) = Self::cost_columns(ox);
        let page_t = a.page_swap.value.clamp(0.0, 1.0);
        let row_alpha = alpha * smoothstep(0.0, 1.0, page_t);
        let row_dx = a.page_dir * 8.0 * (1.0 - page_t);

        for (slot, i) in s.visible().enumerate() {
            let m = &models[i];
            let sum = m.summary(s.day, prefs.period);
            let y = oy + cost_row_y(slot);
            if slot > 0 {
                inset_line_a(
                    ox + 28.0,
                    y - COST_ROW_HEIGHT * 0.5,
                    340.0,
                    row_alpha * 0.65,
                );
            }
            let row_hov = a.cost_row_hover[slot].value.clamp(0.0, 1.0);
            row_hover_a(
                rect(
                    ox + SETTINGS_PAD + 3.0,
                    y - COST_ROW_HEIGHT * 0.5 + 2.0,
                    SETTINGS_CONTENT_W - 6.0,
                    COST_ROW_HEIGHT - 4.0,
                ),
                8.0,
                row_hov,
                row_alpha,
            );

            // Compact icon + rail visibility status dot (click toggles rail visibility)
            let enabled_t = a.row_enabled[slot].value.clamp(0.0, 1.0);
            self.icons.draw(
                &m.name,
                ox + 32.0 + row_dx,
                y,
                15.0,
                row_alpha * (0.38 + 0.62 * enabled_t),
                prefs.appearance.colored_icons,
            );
            circle_a(
                ox + 40.5 + row_dx,
                y + 6.0,
                3.4,
                Color(0x1e2027, 0xf6f8fb),
                row_alpha,
            );
            circle_a(
                ox + 40.5 + row_dx,
                y + 6.0,
                2.4,
                lerp_color(MUTE, ACCENT, enabled_t),
                row_alpha * (0.40 + 0.60 * enabled_t),
            );
            if interactive {
                self.hit(
                    rect(
                        ox + SETTINGS_PAD,
                        y - COST_ROW_HEIGHT * 0.5,
                        32.0,
                        COST_ROW_HEIGHT,
                    ),
                    Action::ToggleModel(i),
                );
            }

            let (mut label, source) = m.display_labels();
            if let Some((_, mode)) = source.split_once(" · ") {
                label = format!(
                    "{} {mode}",
                    label.split_whitespace().next_back().unwrap_or(&label)
                );
            }
            text_w(
                &label,
                ox + 49.0 + row_dx,
                y,
                12.0,
                W_MEDIUM,
                TEXT,
                row_alpha,
                0.0,
                103.0,
                false,
            );
            sparkline_bars(ox + 156.0 + row_dx, y + 6.0, m.sparkline(s.day), row_alpha);

            if summary_a > 0.004 {
                let values = [sum.percent(), sum.money_label(prefs), sum.left(prefs)];
                for (col_idx, ((value, x), w)) in
                    values.iter().zip(columns).zip(col_widths).enumerate()
                {
                    let c = if value == "—" {
                        MUTE
                    } else if col_idx == 0 {
                        TEXT
                    } else {
                        lerp_color(DIM, TEXT, 0.7)
                    };
                    text_w(
                        value,
                        x + row_dx,
                        y,
                        11.5,
                        if col_idx == 0 { W_MEDIUM } else { W_REGULAR },
                        c,
                        summary_a * page_t,
                        1.0,
                        w,
                        true,
                    );
                }
            }
            if detail_a > 0.004 {
                let values = [
                    compact(sum.headline()),
                    format!("{:.3}", m.effective_rates()[0]),
                    format!("{:.3}", m.effective_rates()[1]),
                ];
                for ((value, x), w) in values.iter().zip(columns).zip(col_widths) {
                    text_w(
                        value,
                        x + row_dx,
                        y,
                        11.5,
                        W_REGULAR,
                        TEXT,
                        detail_a * page_t,
                        1.0,
                        w,
                        true,
                    );
                }
            }
            if interactive {
                self.hit(
                    rect(ox + 48.0, y - COST_ROW_HEIGHT * 0.5, 332.0, COST_ROW_HEIGHT),
                    Action::Edit(Some(i)),
                );
            }
        }
    }

    fn paint_costs(
        &mut self,
        s: &State,
        a: &Anim,
        ox: f64,
        oy: f64,
        alpha: f64,
        interactive: bool,
    ) {
        let prefs = s.db.settings;
        let models = s.db.models();
        let light = is_light();
        let detail_t = a.detail_t.value.clamp(0.0, 1.0);
        let summary_a = alpha * (1.0 - detail_t);
        let detail_a = alpha * detail_t;

        // Top control row: Overview | Rates switcher + Add model button
        self.segmented(
            rect(ox + SETTINGS_PAD, oy + 95.0, 172.0, 28.0),
            &["Overview", "Rates"],
            detail_t,
            11.5,
            alpha,
            interactive,
            |i| Action::SetDetail(i == 1),
        );

        let add_r = rect(
            ox + ADD_BTN_COSTS.origin.x,
            oy + ADD_BTN_COSTS.origin.y,
            ADD_BTN_COSTS.size.width,
            ADD_BTN_COSTS.size.height,
        );
        pill_btn_a(add_r, 8.5, a.add_hover.value, alpha);
        let add_cy = add_r.origin.y + add_r.size.height * 0.5;
        let add_w = measure_w("Add model", 11.5, W_MEDIUM);
        let add_start = add_r.origin.x + (add_r.size.width - (8.0 + 5.0 + add_w)) * 0.5;
        plus_glyph(add_start + 4.0, add_cy, ACCENT, alpha);
        text_w(
            "Add model",
            add_start + 13.0,
            add_cy,
            11.5,
            W_MEDIUM,
            TEXT,
            alpha,
            0.0,
            68.0,
            false,
        );
        if interactive {
            self.hit(add_r, Action::Edit(None));
        }

        // Main table card
        let table_r = rect(ox + SETTINGS_PAD, oy + 131.0, SETTINGS_CONTENT_W, 232.0);
        card_a(table_r, 13.0, alpha);

        // Table header strip
        let head_y = oy + 144.0;
        let (columns, col_widths) = Self::cost_columns(ox);
        text_w(
            "MODEL",
            ox + 28.0,
            head_y,
            10.0,
            W_SEMIBOLD,
            MUTE,
            alpha,
            0.0,
            100.0,
            false,
        );
        if summary_a > 0.004 {
            for ((label, x), w) in ["USED", "SPENT", "LEFT"]
                .iter()
                .zip(columns)
                .zip(col_widths)
            {
                text_w(
                    label, x, head_y, 10.0, W_SEMIBOLD, MUTE, summary_a, 1.0, w, false,
                );
            }
        }
        if detail_a > 0.004 {
            for ((label, x), w) in [
                if models
                    .iter()
                    .any(|m| m.summary(s.day, prefs.period).managed)
                {
                    "NEW"
                } else {
                    "TOKENS"
                },
                "IN / 1M",
                "OUT / 1M",
            ]
            .iter()
            .zip(columns)
            .zip(col_widths)
            {
                text_w(
                    label, x, head_y, 10.0, W_SEMIBOLD, MUTE, detail_a, 1.0, w, false,
                );
            }
        }
        inset_line_a(
            ox + SETTINGS_PAD + 1.0,
            oy + 157.0,
            SETTINGS_CONTENT_W - 2.0,
            alpha,
        );

        let mut total = Summary::default();
        let mut token_only = false;
        let mut money_only = false;
        let mut trend_today = 0.0;
        let mut trend_week_avg = 0.0;
        for m in models {
            let sum = m.summary(s.day, prefs.period);
            total.add(sum);
            token_only |= sum.budget == 0.0;
            money_only |= sum.budget > 0.0;
            if let Some(rel) = m.trend_vs_week(s.day) {
                let w = if m.daily > 0.0 || sum.spent > 0.0 {
                    sum.spent.max(0.01)
                } else {
                    (sum.headline() as f64).max(1.0)
                };
                trend_today += rel * w;
                trend_week_avg += w;
            }
        }

        let rows = rect(
            ox + SETTINGS_PAD,
            oy + 158.,
            SETTINGS_CONTENT_W,
            COST_ROW_HEIGHT * COSTS_PER_PAGE as f64,
        );
        self.paint_pages(s, a, ox, oy, alpha, interactive, rows, Self::cost_rows);

        if models.is_empty() {
            text_w(
                "No models yet",
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 224.0,
                14.0,
                W_SEMIBOLD,
                TEXT,
                alpha,
                0.5,
                320.0,
                false,
            );
            text_w(
                "Use Claude, Codex, Gemini or click + Add model.",
                ox + anim::SETTINGS_WIDTH * 0.5,
                oy + 247.0,
                11.5,
                W_REGULAR,
                DIM,
                alpha,
                0.5,
                320.0,
                false,
            );
        }

        // Totals footer inside table card
        inset_line_a(
            ox + SETTINGS_PAD + 1.0,
            oy + 329.0,
            SETTINGS_CONTENT_W - 2.0,
            alpha,
        );
        let tot_y = oy + 346.0;
        if detail_a > 0.004 {
            let split = if total.managed {
                format!(
                    "In {} · Out {} · Read {} · Write {}",
                    compact(total.input),
                    compact(total.output),
                    compact(total.cached),
                    compact(total.write)
                )
            } else if total.reasoning > 0 {
                format!(
                    "In {} · Out {} · Cache {} · Think {}",
                    compact(total.input),
                    compact(total.output),
                    compact(total.cached),
                    compact(total.reasoning)
                )
            } else if total.tokens > 0 {
                format!(
                    "In {} · Out {} · Cache {}",
                    compact(total.input),
                    compact(total.output),
                    compact(total.cached)
                )
            } else {
                "Click a model row to inspect or edit its cache rates.".to_string()
            };
            text_w(
                &split,
                ox + 28.0,
                tot_y,
                11.0,
                W_MEDIUM,
                DIM,
                detail_a,
                0.0,
                344.0,
                true,
            );
        }
        if summary_a > 0.004 {
            text_w(
                "Total",
                ox + 28.0,
                tot_y,
                12.5,
                W_SEMIBOLD,
                TEXT,
                summary_a,
                0.0,
                100.0,
                false,
            );
            let mixed = total.managed || token_only && money_only || models.is_empty();
            let mut values = [total.percent(), total.money_label(prefs), total.left(prefs)];
            if mixed {
                values[0] = "—".into();
                values[2] = "—".into();
            }
            for ((value, x), w) in values.iter().zip(columns).zip([50.0, 82.0, 54.0]) {
                text_w(
                    value,
                    x,
                    tot_y,
                    12.0,
                    W_SEMIBOLD,
                    if value == "—" { MUTE } else { TEXT },
                    summary_a,
                    1.0,
                    w,
                    true,
                );
            }
        }

        // Insights & activity summary card
        let day_prog = storage::day_progress();
        let (insight_text, insight_col, tinted) = if let Some(hit) = total.cache_hit_rate() {
            let pct = (hit * 100.0).round() as u64;
            if total.cache_saved >= 0.005 {
                let mut msg = format!("{pct}% cached · saved {}", prefs.money(total.cache_saved));
                if prefs.period == Period::Today
                    && total.budget > 0.0
                    && let Some(pace) = total.projected_daily_spend(day_prog)
                    && pace > total.budget * 0.85
                {
                    msg.push_str(&format!(" · Pace {}/d", prefs.money(pace)));
                }
                (msg, MINT, Some(MINT))
            } else {
                (format!("{pct}% prompt cache hit rate"), MINT, Some(MINT))
            }
        } else if prefs.period == Period::Today
            && total.budget > 0.0
            && let Some(pace) = total.projected_daily_spend(day_prog)
            && pace > total.budget * 0.85
        {
            (
                format!(
                    "Burn pace: {}/day vs {} cap",
                    prefs.money(pace),
                    prefs.money(total.budget)
                ),
                AMBER,
                Some(AMBER),
            )
        } else if let Some(tps) = total.tok_per_sec() {
            (
                format!("Local inference speed: {tps:.0} tok/s"),
                MINT,
                Some(MINT),
            )
        } else {
            let fallback = match prefs.source {
                Source::Live => "Auto-captures Claude, Codex, Gemini, OpenCode, Cline & Pi.",
                Source::Manual => "Click any model to edit today's usage and pricing.",
            };
            (fallback.to_string(), DIM, None)
        };

        let insight_r = rect(ox + SETTINGS_PAD, oy + 371.0, SETTINGS_CONTENT_W, 48.0);
        if let Some(tint) = tinted {
            rounded_a(
                insight_r,
                11.0,
                tint,
                alpha * if light { 0.09 } else { 0.11 },
            );
            rounded_stroke_a(insight_r, 11.0, tint, alpha * 0.24, 1.0);
        } else {
            card_a(insight_r, 11.0, alpha);
        }

        text_w(
            &insight_text,
            ox + 28.0,
            oy + 387.0,
            11.5,
            W_MEDIUM,
            insight_col,
            alpha,
            0.0,
            340.0,
            false,
        );

        if !models.is_empty() {
            let tokens = compact(total.tokens);
            let mut footer = if total.managed {
                format!("{} new · {tokens} total", compact(total.headline()))
            } else {
                format!("{tokens} tokens")
            };
            if total.calls > 0 {
                footer.push_str(&format!("  ·  {} calls", total.calls));
                if let Some(tps) = total.tok_per_sec() {
                    footer.push_str(&format!("  ·  {tps:.0} tok/s"));
                } else if total.spent > 0.0 {
                    footer.push_str(&format!(
                        "  ·  {}/call",
                        prefs.money(total.spent / total.calls as f64)
                    ));
                }
            } else {
                footer.push_str(&format!(
                    "  ·  {} day{}",
                    prefs.period.days(),
                    if prefs.period.days() == 1 { "" } else { "s" }
                ));
            }
            if prefs.period == Period::Today && trend_week_avg > 0.0 {
                let pct = ((trend_today / trend_week_avg) * 100.0).round() as i64;
                if pct != 0 {
                    let sign = if pct > 0 { "+" } else { "" };
                    footer.push_str(&format!("  ·  {sign}{pct}% vs 7d"));
                }
            }
            let mut footer_alpha = alpha;
            for (slot, i) in s.visible().enumerate() {
                let hover = a.cost_row_hover[slot].value;
                if hover > 0.01 {
                    footer_alpha *= 1.0 - smoothstep(0.0, 0.5, hover);
                    text_w(
                        &format!("{}  ·  Click to edit", models[i].name),
                        ox + 28.0,
                        oy + 405.0,
                        10.5,
                        W_MEDIUM,
                        TEXT,
                        alpha * smoothstep(0.5, 1.0, hover),
                        0.0,
                        340.0,
                        false,
                    );
                }
            }
            text_w(
                &footer,
                ox + 28.0,
                oy + 405.0,
                10.5,
                W_REGULAR,
                DIM,
                footer_alpha,
                0.0,
                340.0,
                true,
            );
        }

        if s.error.is_empty() {
            if s.costs_pages() > 1 {
                self.pager(
                    s,
                    ox + anim::SETTINGS_WIDTH * 0.5,
                    oy + 441.0,
                    136.0,
                    alpha,
                    interactive,
                );
            } else {
                text_w(
                    "Click a model to edit limits & rates · click icon to toggle rail.",
                    ox + anim::SETTINGS_WIDTH * 0.5,
                    oy + 441.0,
                    10.5,
                    W_REGULAR,
                    MUTE,
                    alpha,
                    0.5,
                    356.0,
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meter_follows_the_unfolding_strands_in_order() {
        for (i, hue) in ORB_HUES.iter().enumerate() {
            let stop = meter_color(i as f64 / 2.);
            assert_eq!((stop.0, stop.1), (hue.0, hue.1));
        }
    }

    #[test]
    fn chart_stays_distinct_across_both_orb_gradients() {
        // Check the glass over contrasting desktops, including intermediate colors.
        let luminance = |rgb: u32| {
            let channel = |shift: u32| {
                let c = ((rgb >> shift) & 255) as f64 / 255.;
                if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
        };
        let light = luminance(0xcdd3dc);
        let dark = luminance(0x393b44);
        for step in 0..=100 {
            let color = meter_color(step as f64 / 100.);
            assert!((luminance(color.0) + 0.05) / (dark + 0.05) >= 3.);
            assert!((light + 0.05) / (luminance(color.1) + 0.05) >= 3.);
        }
    }

    #[test]
    fn dial_contrast_respects_solid_and_default_glass() {
        let style = Appearance::default();
        assert_eq!(dial_backing(style.opacity(), style.blur), 0.);
        assert_eq!(dial_backing(1., 0), 0.);
        for blur in [0, 40, 80, 100] {
            let mut previous = 0.;
            for transparency in 0..=80 {
                let alpha = dial_backing(1. - transparency as f64 / 100., blur);
                assert!((previous..=1.).contains(&alpha));
                previous = alpha;
            }
        }
        assert!(dial_backing(0.2, 0) > dial_backing(0.2, 80));
    }

    #[test]
    fn edit_layout_matches_editor_fields_and_stays_inside_body() {
        for source in [Source::Live, Source::Manual] {
            let mut s = State::default();
            s.db.settings.source = source;
            s.db.models_mut().push(Model::new("Codex · demo".into()));
            for idx in [None, Some(0)] {
                let fields = s.editor(idx);
                let layout = edit_layout(idx.is_none(), source == Source::Manual);
                assert_eq!(layout.fields.len(), fields.len());
                for (a_i, a) in layout.fields.iter().enumerate() {
                    assert!(a.origin.y >= 84.0);
                    assert!(a.origin.y + a.size.height <= FOOTER_DIVIDER_Y - 12.0);
                    for b in &layout.fields[a_i + 1..] {
                        let sep_x = a.origin.x + a.size.width <= b.origin.x
                            || b.origin.x + b.size.width <= a.origin.x;
                        let sep_y = a.origin.y + a.size.height <= b.origin.y
                            || b.origin.y + b.size.height <= a.origin.y;
                        assert!(sep_x || sep_y, "overlapping edit fields");
                    }
                }
                if let Some(rm) = layout.remove_rect {
                    assert!(rm.origin.y + rm.size.height <= FOOTER_DIVIDER_Y - 8.0);
                }
            }
        }
    }

    #[test]
    fn minimal_badges_identify_the_host_and_keep_the_model_icon() {
        for (name, icon, badge) in [
            ("Cursor · gemini-4-neon", "gemini", Some("Cursor")),
            (
                "Antigravity · gemini-4-neon-high",
                "gemini",
                Some("Antigravity"),
            ),
            ("Cursor · claude-opus-5-5", "claude", Some("Cursor")),
            ("Antigravity · gpt-6", "openai", Some("Antigravity")),
            ("Cursor · default", "cursor", None),
            ("Antigravity · default", "antigravity", None),
            ("Gemini CLI · gemini-4-neon", "gemini", None),
            ("Codex · gpt-6.3-astra", "openai", None),
            ("Grok · grok-4.7", "grok", None),
        ] {
            assert_eq!(provider(name).0, icon);
            assert_eq!(source_badge(name, icon), badge);
        }
    }

    #[test]
    fn minimal_usage_color_follows_green_yellow_orange_red_ramp() {
        let rgb = |c: Color| ((c.0 >> 16) & 255, (c.0 >> 8) & 255, c.0 & 255);
        // Low (7%, 21%): vibrant emerald green (G dominant)
        for low in [0.07, 0.21] {
            let (r, g, b) = rgb(usage_color(low));
            assert!(g > r && g > b, "expected green at {low}: ({r},{g},{b})");
        }
        // Mid (52%): luminous warm yellow (R and G both high, B low)
        let (r, g, b) = rgb(usage_color(0.52));
        assert!(
            r > 200 && g > 200 && b < 80,
            "expected yellow: ({r},{g},{b})"
        );
        // High (73%): vivid coral orange-red (R dominant, moderate G)
        let (r, g, b) = rgb(usage_color(0.73));
        assert!(
            r > 210 && (60..130).contains(&g) && b < 80,
            "expected orange-red: ({r},{g},{b})"
        );
        // Full (100%): crimson red
        let (r, g, b) = rgb(usage_color(1.0));
        assert!(r > 230 && g < 90 && b < 80, "expected red: ({r},{g},{b})");
    }
}
