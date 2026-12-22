//! Fluid AppKit vector rendering driven by the on-demand spring engine.
use super::*;
use crate::{
    anim::{Anim, rail_total_height, smoothstep},
    update::{UpdateState, Version},
};
use objc2::runtime::AnyObject;
use std::{collections::HashMap, f64::consts::FRAC_PI_2};

const INK: u32 = 0x060708;
const WHITE: u32 = 0xf8f8fa;
const DIM: u32 = 0xa4a5ab;
const MUTE: u32 = 0x77797f;
const LINE: u32 = 0x222326;
const MINT: u32 = 0x5af7cc;
const AMBER: u32 = 0xffc456;
const RED: u32 = 0xff6477;
const PURPLE: u32 = 0xb48aff;

pub fn color_a(c: u32, alpha: f64) -> Retained<NSColor> {
    let channel = |n: u32| ((c >> n) & 255) as f64 / 255.0;
    NSColor::colorWithSRGBRed_green_blue_alpha(
        channel(16),
        channel(8),
        channel(0),
        alpha.clamp(0.0, 1.0),
    )
}

fn lerp_color(a: u32, b: u32, t: f64) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |shift: u32| {
        let ca = ((a >> shift) & 255) as f64;
        let cb = ((b >> shift) & 255) as f64;
        (ca + (cb - ca) * t).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

fn rounded_a(r: NSRect, radius: f64, c: u32, alpha: f64) {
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

fn circle_a(x: f64, y: f64, r: f64, c: u32, alpha: f64) {
    rounded_a(rect(x - r, y - r, r * 2.0, r * 2.0), r, c, alpha)
}

fn line_a(x: f64, y: f64, width: f64, alpha: f64) {
    rounded_a(rect(x, y, width, 1.0), 0.0, LINE, alpha)
}

#[allow(clippy::too_many_arguments)]
fn text_a(s: &str, x: f64, y: f64, size: f64, c: u32, alpha: f64, align: f64, width: f64) {
    if alpha <= 0.004 {
        return;
    }
    let font = NSFont::systemFontOfSize_weight(size, if size >= 14.0 { 0.12 } else { 0.0 });
    let fg = color_a(c, alpha);
    // Both values are immutable objects of the types required by these AppKit keys.
    unsafe {
        let attrs = NSDictionary::<NSString, AnyObject>::from_slices(
            &[NSFontAttributeName, NSForegroundColorAttributeName],
            &[&font, &fg],
        );
        let mut label = NSString::from_str(s);
        let mut measured = label.sizeWithAttributes(Some(&attrs));
        if measured.width > width {
            let mut end = s.len();
            while measured.width > width && end > 0 {
                end = s[..end].char_indices().next_back().unwrap().0;
                label = NSString::from_str(&format!("{}…", &s[..end]));
                measured = label.sizeWithAttributes(Some(&attrs));
            }
        }
        label.drawAtPoint_withAttributes(
            NSPoint::new(x - measured.width * align, y - measured.height / 2.0),
            Some(&attrs),
        );
    }
}

fn left_a(s: &str, x: f64, y: f64, size: f64, c: u32, alpha: f64, w: f64) {
    text_a(s, x, y, size, c, alpha, 0.0, w)
}
fn mid_a(s: &str, x: f64, y: f64, size: f64, c: u32, alpha: f64, w: f64) {
    text_a(s, x, y, size, c, alpha, 0.5, w)
}
fn right_a(s: &str, x: f64, y: f64, size: f64, c: u32, alpha: f64, w: f64) {
    text_a(s, x, y, size, c, alpha, 1.0, w)
}

/// Smooth rounded left corners + C1-continuous concave shoulders joining the right edge.
/// Safe at every intermediate width/height during morphing (zero self-intersection).
fn shell_tab_path(x: f64, y: f64, w: f64, h: f64, r: f64, lip: f64) -> Retained<NSBezierPath> {
    let w = w.max(2.0);
    let h = h.max(2.0);
    let r = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let lip_y = lip.max(0.0);
    let lip_x = lip_y.min((w - r).max(0.0));
    let p = NSBezierPath::bezierPath();
    let pt = NSPoint::new;
    let a = x + w;
    let b = y + h;
    let k = 0.55228475;

    if lip_y > 0.05 && lip_x > 0.05 {
        p.moveToPoint(pt(a, y - lip_y));
        p.curveToPoint_controlPoint1_controlPoint2(
            pt(a - lip_x, y),
            pt(a, y - lip_y + k * lip_y),
            pt(a - lip_x + k * lip_x, y),
        );
    } else {
        p.moveToPoint(pt(a, y));
    }

    p.lineToPoint(pt(x + r, y));
    p.curveToPoint_controlPoint1_controlPoint2(
        pt(x, y + r),
        pt(x + r - k * r, y),
        pt(x, y + r - k * r),
    );
    p.lineToPoint(pt(x, b - r));
    p.curveToPoint_controlPoint1_controlPoint2(
        pt(x + r, b),
        pt(x, b - r + k * r),
        pt(x + r - k * r, b),
    );

    if lip_y > 0.05 && lip_x > 0.05 {
        p.lineToPoint(pt(a - lip_x, b));
        p.curveToPoint_controlPoint1_controlPoint2(
            pt(a, b + lip_y),
            pt(a - lip_x + k * lip_x, b),
            pt(a, b + lip_y - k * lip_y),
        );
    } else {
        p.lineToPoint(pt(a, b));
    }

    p.closePath();
    p
}

/// Asymmetric gliding card tab extending left from `rail_left` with smooth concave shoulders
/// that seamlessly blend into the rail's rounded top/bottom corners at any vertical position.
#[allow(clippy::too_many_arguments)]
fn card_tab_path(
    rail_left: f64,
    y: f64,
    card_w: f64,
    h: f64,
    r: f64,
    top_lip: f64,
    bot_lip: f64,
    top_join: f64,
    bot_join: f64,
) -> Retained<NSBezierPath> {
    let x = rail_left - card_w;
    let b = y + h;
    let r = r.min(card_w * 0.5).min(h * 0.5).max(0.0);
    let top_right = rail_left + top_join;
    let bot_right = rail_left + bot_join;
    let top_lip_y = top_lip.max(0.0);
    let top_lip_x = top_lip_y.min((top_right - (x + r)).max(0.0));
    let bot_lip_y = bot_lip.max(0.0);
    let bot_lip_x = bot_lip_y.min((bot_right - (x + r)).max(0.0));
    let p = NSBezierPath::bezierPath();
    let pt = NSPoint::new;
    let k = 0.55228475;

    if top_lip_y > 0.05 && top_lip_x > 0.05 {
        p.moveToPoint(pt(top_right, y - top_lip_y));
        p.curveToPoint_controlPoint1_controlPoint2(
            pt(top_right - top_lip_x, y),
            pt(top_right, y - top_lip_y + k * top_lip_y),
            pt(top_right - top_lip_x + k * top_lip_x, y),
        );
    } else {
        p.moveToPoint(pt(top_right, y));
    }

    p.lineToPoint(pt(x + r, y));
    p.curveToPoint_controlPoint1_controlPoint2(
        pt(x, y + r),
        pt(x + r - k * r, y),
        pt(x, y + r - k * r),
    );
    p.lineToPoint(pt(x, b - r));
    p.curveToPoint_controlPoint1_controlPoint2(
        pt(x + r, b),
        pt(x, b - r + k * r),
        pt(x + r - k * r, b),
    );

    if bot_lip_y > 0.05 && bot_lip_x > 0.05 {
        p.lineToPoint(pt(bot_right - bot_lip_x, b));
        p.curveToPoint_controlPoint1_controlPoint2(
            pt(bot_right, b + bot_lip_y),
            pt(bot_right - bot_lip_x + k * bot_lip_x, b),
            pt(bot_right, b + bot_lip_y - k * bot_lip_y),
        );
    } else {
        p.lineToPoint(pt(bot_right, b));
    }

    p.closePath();
    p
}

fn provider(name: &str) -> (&'static str, u32) {
    let n = name.to_lowercase();
    for (terms, id, c) in [
        (
            &["gpt", "openai", "codex", "o1-", "o3-", "o4-"][..],
            "openai",
            PURPLE,
        ),
        (&["claude", "anthropic"], "claude", RED),
        (&["gemini", "gemma", "antigravity"], "gemini", 0x6ba6ff),
        (&["devin"], "devin", 0x72dcff),
        (&["deepseek"], "deepseek", 0x598cff),
        (&["kimi", "moonshot"], "kimi", 0xffae54),
        (&["decider", "perplexity", "sonar"], "perplexity", MINT),
        (
            &["ollama", "llama", "lmstudio", "vllm", "mlx", "local"],
            "ollama",
            0xb8ed76,
        ),
        (&["grok", "xai"], "", 0xe6e8ee),
        (&["qwen"], "", 0x7c6cff),
        (&["mistral", "codestral"], "", 0xff8a3d),
        (&["cursor", "windsurf"], "", 0x6ee7ff),
    ] {
        if terms.iter().any(|t| n.contains(t)) {
            return (id, c);
        }
    }
    ("", MINT)
}

macro_rules! asset {
    ($name:literal) => {
        include_bytes!(concat!("../../icons/", $name, ".svg")).as_slice()
    };
}

#[derive(Default)]
pub struct Icons(HashMap<&'static str, Retained<NSImage>>);

impl Icons {
    fn draw(&mut self, name: &str, x: f64, y: f64, d: f64, alpha: f64) {
        if alpha <= 0.004 {
            return;
        }
        let (id, c) = provider(name);
        let bytes = match id {
            "openai" => asset!("openai"),
            "claude" => asset!("claude"),
            "devin" => asset!("devin"),
            "gemini" => asset!("gemini"),
            "deepseek" => asset!("deepseek"),
            "kimi" => asset!("kimi"),
            "ollama" => asset!("ollama"),
            "perplexity" => asset!("perplexity"),
            _ => &[][..],
        };
        if !bytes.is_empty()
            && !self.0.contains_key(id)
            && let Some(img) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))
        {
            self.0.insert(id, img);
        }
        if let Some(img) = self.0.get(id) {
            unsafe {
                img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    rect(x - d / 2.0, y - d / 2.0, d, d),
                    NSRect::ZERO,
                    NSCompositingOperation::SourceOver,
                    alpha.clamp(0.0, 1.0),
                    true,
                    None,
                )
            }
        } else {
            mid_a(
                &name.chars().take(1).collect::<String>().to_uppercase(),
                x,
                y,
                d * 0.86,
                c,
                alpha,
                d,
            )
        }
    }
}

fn ring(x: f64, y: f64, f: f64, c: u32, alpha: f64, hover: f64) {
    if alpha <= 0.004 {
        return;
    }
    let rad = 18.0 + hover * 0.7;
    let track =
        NSBezierPath::bezierPathWithOvalInRect(rect(x - rad, y - rad, rad * 2.0, rad * 2.0));
    track.setLineWidth(4.0);
    let track_col = lerp_color(0x292a2c, 0x3a3c42, hover);
    color_a(track_col, alpha).setStroke();
    track.stroke();
    let frac = f.clamp(0.0, 1.0);
    if frac > 0.001 {
        let arc = NSBezierPath::bezierPath();
        arc.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
            NSPoint::new(x, y),
            rad,
            -90.0,
            -90.0 + 360.0 * frac,
            false,
        );
        arc.setLineCapStyle(NSLineCapStyle::Round);
        arc.setLineWidth(3.5 + hover * 0.5);
        color_a(c, alpha).setStroke();
        arc.stroke();
    }
}

fn pin(x: f64, y: f64, active_t: f64, c: u32, alpha: f64) {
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

fn gear(x: f64, y: f64, vis: f64, rot: f64, hover: f64) {
    let alpha = vis.clamp(0.0, 1.0);
    if alpha <= 0.004 {
        return;
    }
    let scale = 0.58 + 0.42 * alpha;
    let bg = lerp_color(INK, 0x181a1e, hover);
    circle_a(x, y, 22.0 * scale, bg, alpha);

    let angle_offset = rot * (std::f64::consts::FRAC_PI_3) + hover * 0.22;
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
    let hole = 3.0 * scale;
    p.appendBezierPathWithOvalInRect(rect(x - hole, y - hole, hole * 2.0, hole * 2.0));
    let fg = lerp_color(0xdcdde2, WHITE, hover.max(rot));
    color_a(fg, alpha).setStroke();
    p.setLineJoinStyle(NSLineJoinStyle::Round);
    p.setLineWidth(1.7 * scale);
    p.stroke();
}

/// Vector disclosure chevron that smoothly rotates 90° between collapsed (`t=0`) and expanded (`t=1`).
fn disclosure_chevron(x: f64, y: f64, t: f64, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let ang = t.clamp(0.0, 1.0) * FRAC_PI_2;
    let (sa, ca) = ang.sin_cos();
    let rot = |dx: f64, dy: f64| NSPoint::new(x + dx * ca - dy * sa, y + dx * sa + dy * ca);
    let p = NSBezierPath::bezierPath();
    p.moveToPoint(rot(-2.5, -4.0));
    p.lineToPoint(rot(3.5, 0.0));
    p.lineToPoint(rot(-2.5, 4.0));
    p.closePath();
    color_a(WHITE, alpha).setFill();
    p.fill();
}

/// Tiny 7-bar hairline sparkline showing the last 7 days' relative activity.
fn sparkline_bars(x: f64, y_bottom: f64, bars: [f64; 7], c: u32, alpha: f64) {
    if alpha <= 0.004 || bars.iter().all(|&v| v <= 0.0) {
        return;
    }
    let max_h = 12.0;
    for (i, v) in bars.iter().enumerate() {
        let h = (2.0 + v.clamp(0.0, 1.0) * (max_h - 2.0)).round();
        let bx = x + i as f64 * 3.0;
        let bar_a = if i == 6 { 0.95 } else { 0.36 };
        rounded_a(rect(bx, y_bottom - h, 2.0, h), 1.0, c, alpha * bar_a);
    }
}

/// Compact sliding pill switch for settings toggles.
fn toggle_switch(x: f64, y: f64, t: f64, alpha: f64) {
    if alpha <= 0.004 {
        return;
    }
    let t = t.clamp(0.0, 1.0);
    let track_col = lerp_color(0x25272b, MINT, t);
    rounded_a(rect(x, y, 34.0, 18.0), 9.0, track_col, alpha);
    let knob_x = x + 9.0 + t * 16.0;
    let knob_col = lerp_color(0xd8dae0, INK, t * 0.75);
    circle_a(knob_x, y + 9.0, 6.5, knob_col, alpha);
}

pub struct Canvas<'a> {
    pub icons: &'a mut Icons,
    pub hits: &'a mut Vec<(NSRect, Action)>,
    pub canvas_w: f64,
    pub canvas_h: f64,
}

impl Canvas<'_> {
    fn hit(&mut self, r: NSRect, a: Action) {
        self.hits.push((r, a))
    }

    pub fn paint(&mut self, s: &State, a: &Anim, update: &UpdateState) {
        self.hits.clear();
        let right = self.canvas_w;
        let center_y = self.canvas_h * 0.5;

        let shell_w = a.shell_w.value.max(4.0);
        let shell_h = a.shell_h.value.max(4.0);
        let shell_x = right - shell_w;
        let shell_y = center_y + a.shell_top.value;
        let shell_r = a.shell_r.value.max(0.0);
        let shell_lip = a.shell_lip.value.max(0.0);

        // 1. Hover / pin detail card anchored to the rail left edge (never kicks outward when Settings expands)
        let rail_alpha = a.effective_rail_alpha();
        let card_open = a.card_open.value.clamp(0.0, 1.0);
        let card_vis = card_open * smoothstep(220.0, 96.0, shell_w);
        if card_vis > 0.005 {
            let card_rail_left = (right - 68.0).max(shell_x);
            self.paint_hover_card(s, a, right, center_y, card_rail_left, card_vis, rail_alpha);
        }

        // 2. Continuous morphing main black shell (Dot <-> Rail <-> Settings)
        let shell = shell_tab_path(shell_x, shell_y, shell_w, shell_h, shell_r, shell_lip);
        color_a(INK, 1.0).setFill();
        shell.fill();

        // 3. Collapsed edge dot indicator (subtly tinted amber >=80%, red >=100%)
        let dot_a = a.effective_dot_alpha();
        if dot_a > 0.004 {
            let max_frac =
                s.db.models()
                    .iter()
                    .map(|m| m.summary(s.day, s.db.settings.period).fraction())
                    .fold(0.0_f64, f64::max);
            let dot_col = if max_frac >= 1.0 {
                RED
            } else if max_frac >= 0.8 {
                AMBER
            } else {
                WHITE
            };
            let dot_r = 2.3 * (0.65 + 0.35 * dot_a);
            circle_a(right - 9.0, center_y, dot_r, dot_col, dot_a);
        }

        // 4. Rail contents (clipped cleanly to the morphing shell)
        if rail_alpha > 0.004 {
            NSGraphicsContext::saveGraphicsState_class();
            shell.addClip();
            self.paint_rail_contents(s, a, right, center_y, rail_alpha);
            NSGraphicsContext::restoreGraphicsState_class();
        }

        // 5. Settings contents (clipped cleanly to the morphing shell)
        let settings_alpha = a.effective_settings_alpha();
        if settings_alpha > 0.004 {
            NSGraphicsContext::saveGraphicsState_class();
            shell.addClip();
            self.paint_settings_contents(s, a, update, right, center_y, settings_alpha);
            NSGraphicsContext::restoreGraphicsState_class();
        }

        // 6. Floating gear button (glides smoothly beneath Rail & Settings, tucks away in Dot)
        let gear_x = right - 34.0;
        let gear_y = center_y + a.gear_y.value;
        gear(
            gear_x,
            gear_y,
            a.gear_vis.value,
            a.gear_rot.value,
            a.gear_hover.value,
        );
        if a.gear_vis.value > 0.35 && matches!(update, UpdateState::Available(_)) {
            let dot_a = a.gear_vis.value.clamp(0.0, 1.0);
            circle_a(gear_x + 12.0, gear_y - 12.0, 3.3, MINT, dot_a);
        }
        if a.gear_vis.value > 0.35 {
            let gear_action = match s.screen {
                Screen::Rail => Some(Action::Sidebar),
                Screen::Sidebar | Screen::Costs | Screen::Edit(_) => Some(Action::Cancel),
                Screen::Dot => None,
            };
            if let Some(act) = gear_action {
                self.hit(rect(gear_x - 24.0, gear_y - 24.0, 48.0, 48.0), act);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_hover_card(
        &mut self,
        s: &State,
        a: &Anim,
        right: f64,
        center_y: f64,
        rail_left: f64,
        card_open: f64,
        rail_alpha: f64,
    ) {
        let models = s.db.models();
        let rh = rail_total_height(s);
        let rail_top = center_y - rh * 0.5 + 24.0;
        let rail_bottom = rail_top + (rh - 104.0);

        let (width, card_h) = anim::card_dimensions(s.db.settings.verbose);
        let card_w = (width * card_open).max(1.0);
        let card_y = rail_top + a.card_slot_y.value;

        let space_above = (card_y - rail_top).max(0.0);
        let space_below = (rail_bottom - (card_y + card_h)).max(0.0);
        let open_curve = smoothstep(0.0, 0.25, card_open);
        let top_join = 24.0 * smoothstep(24.0, 0.0, space_above) * open_curve;
        let bot_join = 24.0 * smoothstep(24.0, 0.0, space_below) * open_curve;
        let top_lip = space_above.min(21.0) * open_curve;
        let bot_lip = space_below.min(21.0) * open_curve;

        let path = card_tab_path(
            rail_left, card_y, card_w, card_h, 22.0, top_lip, bot_lip, top_join, bot_join,
        );
        color_a(INK, 1.0).setFill();
        path.fill();

        // Fade card content in smoothly across the expansion tail.
        let card_content_gate = smoothstep(0.32, 0.94, card_open) * rail_alpha;
        if card_content_gate <= 0.004 {
            return;
        }

        let card_x = rail_left - card_w;
        // Subtle horizontal settle as card slides out
        let slide_x = (1.0 - card_open.min(1.0)) * 12.0;

        NSGraphicsContext::saveGraphicsState_class();
        path.addClip();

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
                let interactive = s.screen == Screen::Rail && s.open() == Some(curr_idx);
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

        // Keep pin button hit area steady at resting card X when active
        let _ = right;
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
        let prefs = s.db.settings;
        let summary = m.summary(s.day, prefs.period);
        let c = provider(&m.name).1;
        let (width, _) = anim::card_dimensions(prefs.verbose);
        let pin_t = s
            .rail_visible()
            .position(|i| i == idx)
            .map_or(0.0, |slot| a.pin_active[slot].value.clamp(0.0, 1.0));
        left_a(
            &m.name,
            ox + 18.0,
            y + 17.0,
            12.0,
            WHITE,
            alpha,
            width - 52.0,
        );
        pin(ox + width - 18.0, y + 17.0, pin_t, c, alpha);
        if interactive {
            self.hit(rect(ox + width - 39.0, y, 39.0, 38.0), Action::Pin(idx));
        }

        let token = (prefs.display == Display::Tokens || summary.budget == 0.0)
            && !(summary.tokens == 0 && summary.spent > 0.0);
        let spent = if token {
            compact(summary.tokens)
        } else {
            prefs.money(summary.spent)
        };
        let left_value = if token && summary.cap > 0 {
            compact(summary.cap.saturating_sub(summary.tokens))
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
            left_a(value, col, y + 41.0, 17.0, WHITE, alpha, step - 2.0);
            left_a(desc, col, y + 59.0, 10.5, DIM, alpha, 80.0);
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
                y + 76.0,
                9.5,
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
                y + 96.0,
                10.5,
                WHITE,
                alpha,
                width - 28.0,
            );
            sparkline_bars(ox + 18.0, y + 121.0, m.sparkline(s.day), c, alpha);
            let mut trend = String::from("7 days");
            if summary.calls > 0 {
                trend.push_str(&format!("  ·  {} calls", compact(summary.calls)));
            }
            if summary.reasoning > 0 {
                trend.push_str(&format!("  ·  {} think", compact(summary.reasoning)));
            }
            left_a(&trend, ox + 46.0, y + 115.0, 10.0, DIM, alpha, width - 54.0);
        }
    }

    fn paint_rail_contents(&mut self, s: &State, a: &Anim, right: f64, center_y: f64, alpha: f64) {
        let prefs = s.db.settings;
        let rh = rail_total_height(s);
        let rail_top = center_y - rh * 0.5 + 24.0;
        let x = right - 34.0 + (1.0 - alpha) * 8.0;
        let interactive = s.screen == Screen::Rail;

        let pitch = anim::rail_slot_pitch(s);
        if s.rail_visible().next().is_none() {
            mid_a("+", x, rail_top + 35.0, 24.0, WHITE, alpha, 42.0);
            mid_a("Model", x, rail_top + 63.0, 11.0, DIM, alpha, 58.0);
            if interactive {
                self.hit(rect(right - 68.0, rail_top, 68.0, 88.0), Action::Costs);
            }
        }

        for (slot, i) in s.rail_visible().enumerate() {
            let m = &s.db.models()[i];
            let summary = m.summary(s.day, prefs.period);
            let y = rail_top + slot as f64 * pitch;
            let ring_y = y + pitch * 0.5 - 11.0;
            let c = provider(&m.name).1;
            let frac = a.ring_frac[slot].value;
            let hov = a.slot_hover[slot].value.clamp(0.0, 1.0);

            ring(x, ring_y, frac, c, alpha, hov);
            self.icons.draw(&m.name, x, ring_y, 19.0 + hov * 0.8, alpha);
            let label = match prefs.display {
                Display::Percent => summary.percent(),
                Display::Money => format!("{} · {}", prefs.money(summary.spent), summary.percent()),
                Display::Tokens => compact(summary.tokens),
            };
            mid_a(
                &label,
                x,
                ring_y + 32.0,
                if prefs.display == Display::Money {
                    9.0
                } else {
                    13.0
                },
                WHITE,
                alpha,
                66.0,
            );
            if interactive {
                self.hit(rect(right - 68.0, y, 68.0, pitch), Action::Pin(i));
            }
        }
    }

    fn pager(&mut self, s: &State, x: f64, y: f64, width: f64, alpha: f64, interactive: bool) {
        mid_a("‹", x - width / 2.0 + 6.0, y, 18.0, DIM, alpha, 12.0);
        mid_a("›", x + width / 2.0 - 6.0, y, 18.0, DIM, alpha, 12.0);
        mid_a(
            &format!("{}/{}", s.costs_page + 1, s.costs_pages()),
            x,
            y,
            10.0,
            WHITE,
            alpha,
            width - 20.0,
        );
        if interactive {
            self.hit(
                rect(x - width / 2.0 - 4.0, y - 12.0, width / 2.0 + 4.0, 24.0),
                Action::Page(-1),
            );
            self.hit(rect(x, y - 12.0, width / 2.0 + 4.0, 24.0), Action::Page(1));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn segment(
        &mut self,
        ox: f64,
        oy: f64,
        y: f64,
        title: &str,
        items: &[&str],
        pos: f64,
        row: usize,
        alpha: f64,
        interactive: bool,
    ) {
        left_a(title, ox + 20.0, oy + y, 12.0, DIM, alpha, 315.0);
        rounded_a(
            rect(ox + 20.0, oy + y + 15.0, 320.0, 39.0),
            11.0,
            0x101113,
            alpha,
        );
        let step = 314.0 / items.len() as f64;

        // Smoothly sliding active pill thumb
        let clamped_pos = pos.clamp(0.0, (items.len().saturating_sub(1)) as f64);
        let pill_x = ox + 23.0 + step * clamped_pos;
        rounded_a(
            rect(pill_x, oy + y + 18.0, step, 33.0),
            8.0,
            0x2b2c2f,
            alpha,
        );

        for (i, label) in items.iter().enumerate() {
            let x = ox + 23.0 + step * i as f64;
            let r = rect(x, oy + y + 18.0, step, 33.0);
            let active = (1.0 - (pos - i as f64).abs()).clamp(0.0, 1.0);
            let fg = lerp_color(DIM, WHITE, active);
            mid_a(
                label,
                x + step / 2.0,
                oy + y + 34.0,
                12.0,
                fg,
                alpha,
                step - 4.0,
            );
            if interactive {
                self.hit(r, Action::Select(row, i))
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
        let ox = right - 360.0 + (1.0 - alpha) * 8.0;
        let oy = center_y - 272.0;
        let interactive = matches!(s.screen, Screen::Sidebar | Screen::Costs | Screen::Edit(_));

        // Close (×) button with smooth hover brighten
        let close_bg = lerp_color(0x151618, 0x25272b, a.close_hover.value);
        let close_fg = lerp_color(DIM, WHITE, a.close_hover.value);
        circle_a(ox + 326.0, oy + 51.0, 13.0, close_bg, alpha);
        mid_a("×", ox + 326.0, oy + 50.0, 17.0, close_fg, alpha, 20.0);
        if interactive {
            self.hit(rect(ox + 306.0, oy + 31.0, 40.0, 40.0), Action::Cancel);
        }

        // Header: smooth crossfade between "Sidebar / Token costs" tabs and Edit title
        let edit_t = a.edit_mode_t.value.clamp(0.0, 1.0);
        let tab_header_a = alpha * (1.0 - edit_t);
        if tab_header_a > 0.004 {
            let costs_t = a.costs_tab_t.value.clamp(0.0, 1.0);
            let sidebar_col = lerp_color(WHITE, MUTE, costs_t);
            let costs_col = lerp_color(MUTE, WHITE, costs_t);
            left_a(
                "Sidebar",
                ox + 20.0,
                oy + 51.0,
                16.0,
                sidebar_col,
                tab_header_a,
                115.0,
            );
            left_a(
                "Token costs",
                ox + 96.0,
                oy + 51.0,
                16.0,
                costs_col,
                tab_header_a,
                115.0,
            );
            if interactive && !matches!(s.screen, Screen::Edit(_)) {
                self.hit(rect(ox + 16.0, oy + 33.0, 74.0, 36.0), Action::Sidebar);
                self.hit(rect(ox + 92.0, oy + 33.0, 125.0, 36.0), Action::Costs);
            }
        }
        let edit_header_a = alpha * edit_t;
        if edit_header_a > 0.004 {
            let edit_index = match a.settings_curr {
                Screen::Edit(i) => i,
                _ => match a.settings_prev {
                    Some(Screen::Edit(i)) => i,
                    _ => None,
                },
            };
            let name = edit_index
                .and_then(|i| s.db.models().get(i).map(|m| m.name.as_str()))
                .unwrap_or("Add model");
            left_a(
                name,
                ox + 20.0,
                oy + 51.0,
                16.0,
                WHITE,
                edit_header_a,
                275.0,
            );
        }

        // Settings body: smooth crossfade + subtle directional slide on tab / edit changes
        let swap = a.settings_swap.value.clamp(0.0, 1.0);
        let dir = a.settings_slide_dir;
        if let Some(prev) = a.settings_prev
            && swap < 0.999
        {
            let out_a = smoothstep(0.40, 0.0, swap) * alpha;
            let dx = -dir * 10.0 * swap;
            self.paint_settings_body(s, a, update, prev, ox + dx, oy, out_a, false);
        }

        let in_t = if a.settings_prev.is_some() {
            smoothstep(0.32, 1.0, swap)
        } else {
            1.0
        };
        let in_a = in_t * alpha;
        let dx = if a.settings_prev.is_some() {
            dir * 10.0 * (1.0 - in_t)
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

        if !s.error.is_empty() {
            left_a(&s.error, ox + 20.0, oy + 402.0, 12.0, RED, alpha, 320.0)
        }

        // Primary CTA pill ("Save changes" / "Done") with smooth hover brighten
        let r = rect(ox + 16.0, oy + 421.0, 328.0, 45.0);
        let btn_col = lerp_color(0xf0f1f4, 0xffffff, a.save_hover.value);
        rounded_a(r, 22.5, btn_col, alpha);
        if tab_header_a > 0.004 {
            mid_a(
                "Save changes",
                ox + 180.0,
                oy + 443.0,
                14.0,
                INK,
                tab_header_a,
                300.0,
            );
        }
        if edit_header_a > 0.004 {
            mid_a(
                "Done",
                ox + 180.0,
                oy + 443.0,
                14.0,
                INK,
                edit_header_a,
                300.0,
            );
        }
        if interactive {
            self.hit(r, Action::Save)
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
        match screen {
            Screen::Sidebar => {
                let cur = prefs.currency();
                let money_seg = format!("{} and %", cur.symbol().trim());
                self.segment(
                    ox,
                    oy,
                    79.0,
                    "Show on the rings",
                    &["Percent", &money_seg, "Tokens"],
                    a.seg_pos[0].value,
                    0,
                    alpha,
                    interactive,
                );
                self.segment(
                    ox,
                    oy,
                    143.0,
                    "Usage data",
                    &["Demo", "Manual", "Live feed"],
                    a.seg_pos[1].value,
                    1,
                    alpha,
                    interactive,
                );
                self.segment(
                    ox,
                    oy,
                    207.0,
                    "Period",
                    &["Today", "Last 7 days", "Last 30 days"],
                    a.seg_pos[2].value,
                    2,
                    alpha,
                    interactive,
                );

                for (y, title, hint, hover, t, action) in [
                    (
                        284.0,
                        "Auto-capture",
                        "Claude, Codex & local models",
                        a.capture_hover.value,
                        a.auto_capture_t.value,
                        Action::AutoCapture,
                    ),
                    (
                        314.0,
                        "Verbose",
                        "Token split & trend on hover",
                        a.verbose_hover.value,
                        a.verbose_t.value,
                        Action::Verbose,
                    ),
                ] {
                    let area = rect(ox + 14.0, oy + y - 14.0, 332.0, 28.0);
                    if hover > 0.01 {
                        rounded_a(area, 9.0, 0x17191d, alpha * hover);
                    }
                    left_a(title, ox + 20.0, oy + y, 12.0, WHITE, alpha, 85.0);
                    left_a(hint, ox + 110.0, oy + y, 11.0, MUTE, alpha, 190.0);
                    toggle_switch(ox + 306.0, oy + y - 9.0, t, alpha);
                    if interactive {
                        self.hit(area, action);
                    }
                }
                let cur_hov = a.currency_hover.value.clamp(0.0, 1.0);
                if cur_hov > 0.01 {
                    rounded_a(
                        rect(ox + 14.0, oy + 342.0, 198.0, 30.0),
                        9.0,
                        0x17191d,
                        alpha * cur_hov,
                    );
                }
                let cur = prefs.currency();
                let cur_label = format!("Currency    {} {}  ▾", cur.symbol().trim(), cur.code());
                left_a(&cur_label, ox + 20.0, oy + 357.0, 12.0, WHITE, alpha, 192.0);
                if interactive {
                    self.hit(rect(ox + 14.0, oy + 341.0, 200.0, 33.0), Action::Currency);
                }
                right_a(
                    "Quit TokenRail",
                    ox + 340.0,
                    oy + 357.0,
                    12.0,
                    DIM,
                    alpha,
                    115.0,
                );
                if interactive {
                    self.hit(rect(ox + 222.0, oy + 341.0, 121.0, 33.0), Action::Quit);
                }

                if s.error.is_empty() {
                    let upd_hov = a.update_hover.value.clamp(0.0, 1.0);
                    let row_rect = rect(ox + 16.0, oy + 379.0, 328.0, 30.0);
                    let ver = Version::current();
                    match update {
                        UpdateState::Available(rel) => {
                            let bg = lerp_color(0x0f211c, 0x16322a, upd_hov);
                            rounded_a(row_rect, 9.0, bg, alpha);
                            left_a(
                                "Update available",
                                ox + 26.0,
                                oy + 394.0,
                                12.0,
                                MINT,
                                alpha,
                                150.0,
                            );
                            right_a(
                                &format!("Install {}  ↓", rel.tag),
                                ox + 334.0,
                                oy + 394.0,
                                12.0,
                                WHITE,
                                alpha,
                                150.0,
                            );
                        }
                        UpdateState::Installing(msg) => {
                            rounded_a(row_rect, 9.0, 0x131518, alpha);
                            mid_a(msg, ox + 180.0, oy + 394.0, 12.0, MINT, alpha, 310.0);
                        }
                        UpdateState::ReadyToRelaunch(_) => {
                            rounded_a(row_rect, 9.0, 0x0f211c, alpha);
                            mid_a(
                                "Relaunching…",
                                ox + 180.0,
                                oy + 394.0,
                                12.0,
                                MINT,
                                alpha,
                                310.0,
                            );
                        }
                        UpdateState::Checking => {
                            left_a(
                                &format!("v{ver}"),
                                ox + 20.0,
                                oy + 394.0,
                                11.0,
                                MUTE,
                                alpha,
                                120.0,
                            );
                            right_a(
                                "Checking for updates…",
                                ox + 340.0,
                                oy + 394.0,
                                11.0,
                                DIM,
                                alpha,
                                180.0,
                            );
                        }
                        UpdateState::UpToDate => {
                            if upd_hov > 0.01 {
                                rounded_a(row_rect, 9.0, 0x17191d, alpha * upd_hov);
                            }
                            left_a(
                                &format!("v{ver}  ·  Up to date"),
                                ox + 20.0,
                                oy + 394.0,
                                11.0,
                                MUTE,
                                alpha,
                                200.0,
                            );
                            let fg = lerp_color(DIM, WHITE, upd_hov);
                            right_a("Check", ox + 340.0, oy + 394.0, 11.0, fg, alpha, 80.0);
                        }
                        UpdateState::Idle => {
                            if upd_hov > 0.01 {
                                rounded_a(row_rect, 9.0, 0x17191d, alpha * upd_hov);
                            }
                            left_a(
                                &format!("v{ver}"),
                                ox + 20.0,
                                oy + 394.0,
                                11.0,
                                MUTE,
                                alpha,
                                120.0,
                            );
                            let fg = lerp_color(DIM, WHITE, upd_hov);
                            right_a(
                                "Check for updates",
                                ox + 340.0,
                                oy + 394.0,
                                11.0,
                                fg,
                                alpha,
                                160.0,
                            );
                        }
                        UpdateState::Failed(err) => {
                            if upd_hov > 0.01 {
                                rounded_a(row_rect, 9.0, 0x17191d, alpha * upd_hov);
                            }
                            left_a(err, ox + 20.0, oy + 394.0, 11.0, RED, alpha, 255.0);
                            right_a("Retry", ox + 340.0, oy + 394.0, 11.0, WHITE, alpha, 60.0);
                        }
                    }
                    if interactive {
                        self.hit(rect(ox + 14.0, oy + 378.0, 332.0, 32.0), Action::Update);
                    }
                }
            }
            Screen::Costs => self.paint_costs(s, a, ox, oy, alpha, interactive),
            Screen::Edit(index) => {
                let safe_index = index.filter(|&i| i < s.db.models().len());
                for (i, (label, _)) in s.editor(safe_index).iter().enumerate() {
                    let y = oy + 86.0 + i as f64 * 30.0;
                    left_a(label, ox + 20.0, y, 12.0, DIM, alpha, 144.0);
                    rounded_a(
                        rect(ox + 162.0, y - 13.0, 178.0, 26.0),
                        7.0,
                        0x1b1c1f,
                        alpha,
                    )
                }
                if safe_index.is_some() && prefs.source != Source::Demo {
                    left_a(
                        if s.confirm {
                            "Click again to remove usage"
                        } else {
                            "Remove model"
                        },
                        ox + 20.0,
                        oy + 374.0,
                        12.0,
                        RED,
                        alpha,
                        290.0,
                    );
                    if interactive {
                        self.hit(rect(ox + 16.0, oy + 362.0, 250.0, 24.0), Action::Remove);
                    }
                }
                if s.error.is_empty() {
                    left_a(
                        if prefs.source == Source::Demo {
                            "Example rates per million tokens."
                        } else {
                            "A zero spend limit uses the daily token limit."
                        },
                        ox + 20.0,
                        oy + 401.0,
                        12.0,
                        DIM,
                        alpha,
                        320.0,
                    );
                }
            }
            Screen::Dot | Screen::Rail => {}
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
        let detail_t = a.detail_t.value.clamp(0.0, 1.0);
        let summary_a = alpha * (1.0 - detail_t);
        let detail_a = alpha * detail_t;

        let selectable = prefs.source != Source::Demo;
        if selectable {
            let count = format!("{} / {MAX_RAIL} on rail", s.rail_visible().count());
            right_a(&count, ox + 294.0, oy + 51.0, 11.0, DIM, alpha, 94.0);
            left_a("Rail", ox + 20.0, oy + 78.0, 11.0, MUTE, alpha, 34.0);
        }
        let name_x = if selectable { 58.0 } else { 43.0 };
        left_a("Model", ox + name_x, oy + 78.0, 11.0, MUTE, alpha, 78.0);
        let columns = [ox + 214.0, ox + 277.0, ox + 340.0];
        if summary_a > 0.004 {
            for (label, x) in ["Used", "Spent", "Left"].iter().zip(columns) {
                right_a(label, x, oy + 78.0, 11.0, MUTE, summary_a, 58.0)
            }
        }
        if detail_a > 0.004 {
            for (label, x) in ["Tokens", "In / 1M", "Out / 1M"].iter().zip(columns) {
                right_a(label, x, oy + 78.0, 11.0, MUTE, detail_a, 58.0)
            }
        }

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
                    (sum.tokens as f64).max(1.0)
                };
                trend_today += rel * w;
                trend_week_avg += w;
            }
        }

        let page_t = a.page_swap.value.clamp(0.0, 1.0);
        let row_alpha = alpha * smoothstep(0.0, 1.0, page_t);
        let row_dx = a.page_dir * 8.0 * (1.0 - page_t);

        for (slot, i) in s.visible().enumerate() {
            let m = &models[i];
            let sum = m.summary(s.day, prefs.period);
            let y = oy + cost_row_y(slot);
            let row_hov = a.cost_row_hover[slot].value.clamp(0.0, 1.0);
            if row_hov > 0.01 {
                rounded_a(
                    rect(ox + 12.0, y - 13.0, 336.0, 26.0),
                    9.0,
                    0x17191d,
                    row_alpha * row_hov,
                );
            }
            if selectable {
                toggle_switch(
                    ox + 16.0 + row_dx,
                    y - 9.0,
                    a.row_enabled[slot].value,
                    row_alpha,
                );
                if interactive {
                    self.hit(
                        rect(ox + 12.0, y - COST_ROW_HEIGHT / 2.0, 42.0, COST_ROW_HEIGHT),
                        Action::ToggleModel(i),
                    );
                }
            } else {
                self.icons
                    .draw(&m.name, ox + 28.0 + row_dx, y, 15.0, row_alpha);
            }
            left_a(
                &m.name,
                ox + name_x + row_dx,
                y,
                12.0,
                WHITE,
                row_alpha,
                135.0 - name_x,
            );
            sparkline_bars(
                ox + 139.0 + row_dx,
                y + 6.0,
                m.sparkline(s.day),
                provider(&m.name).1,
                row_alpha,
            );

            if summary_a > 0.004 {
                let values = [sum.percent(), prefs.money(sum.spent), sum.left(prefs)];
                for (value, x) in values.iter().zip(columns) {
                    right_a(value, x + row_dx, y, 12.0, WHITE, summary_a * page_t, 58.0)
                }
            }
            if detail_a > 0.004 {
                let values = [
                    compact(sum.tokens),
                    m.rates[0].to_string(),
                    m.rates[1].to_string(),
                ];
                for (value, x) in values.iter().zip(columns) {
                    right_a(value, x + row_dx, y, 12.0, WHITE, detail_a * page_t, 58.0)
                }
            }
            if interactive {
                self.hit(
                    rect(
                        ox + name_x - 4.0,
                        y - COST_ROW_HEIGHT / 2.0,
                        352.0 - name_x,
                        COST_ROW_HEIGHT,
                    ),
                    Action::Edit(Some(i)),
                );
            }
        }

        if models.is_empty() {
            mid_a(
                "No usage yet",
                ox + 180.0,
                oy + 137.0,
                15.0,
                WHITE,
                alpha,
                310.0,
            );
            mid_a(
                "Add a model below to get started.",
                ox + 180.0,
                oy + 164.0,
                12.0,
                DIM,
                alpha,
                310.0,
            );
        }

        line_a(ox + 20.0, oy + 223.0, 320.0, alpha);
        if detail_a > 0.004 {
            let split = if total.reasoning > 0 {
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
                "Select a model to see its cache rates.".to_string()
            };
            left_a(&split, ox + 20.0, oy + 237.0, 11.5, DIM, detail_a, 320.0);
        }
        if summary_a > 0.004 {
            left_a(
                "Total",
                ox + 20.0,
                oy + 237.0,
                14.0,
                WHITE,
                summary_a,
                100.0,
            );
            let mixed = token_only && money_only || models.is_empty();
            let mut values = [total.percent(), prefs.money(total.spent), total.left(prefs)];
            if mixed {
                values[0] = "—".into();
                values[2] = "—".into()
            }
            for (value, x) in values.iter().zip(columns) {
                right_a(value, x, oy + 237.0, 13.0, WHITE, summary_a, 60.0)
            }
        }

        // High-signal insight line: cache savings, daily burn pace, or local speed
        let day_prog = storage::day_progress();
        let (insight_text, insight_col) = if let Some(hit) = total.cache_hit_rate() {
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
                (msg, MINT)
            } else {
                (format!("{pct}% prompt cache hit rate"), MINT)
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
            )
        } else if let Some(tps) = total.tok_per_sec() {
            (format!("Local inference speed: {tps:.0} tok/s"), MINT)
        } else {
            let fallback = match prefs.source {
                Source::Demo => "Demo estimates use example rates.",
                Source::Live => "Set prices for each model. Rates start at zero.",
                Source::Manual => "Select a model to edit today's usage and rates.",
            };
            (fallback.to_string(), DIM)
        };
        left_a(
            &insight_text,
            ox + 20.0,
            oy + 268.0,
            11.0,
            insight_col,
            alpha,
            320.0,
        );
        line_a(ox + 20.0, oy + 291.0, 320.0, alpha);

        disclosure_chevron(ox + 24.0, oy + 314.0, detail_t, alpha);
        left_a(
            "Token usage and unit prices",
            ox + 38.0,
            oy + 314.0,
            13.0,
            WHITE,
            alpha,
            240.0,
        );
        if interactive {
            self.hit(rect(ox + 15.0, oy + 292.0, 320.0, 43.0), Action::Detail);
        }
        line_a(ox + 20.0, oy + 337.0, 320.0, alpha);

        if prefs.source != Source::Demo {
            left_a(
                "+  Add model",
                ox + 20.0,
                oy + 360.0,
                13.0,
                WHITE,
                alpha,
                210.0,
            );
            if interactive {
                self.hit(rect(ox + 15.0, oy + 340.0, 180.0, 40.0), Action::Edit(None));
            }
        } else {
            left_a(
                "Select a model to edit rates",
                ox + 20.0,
                oy + 360.0,
                12.0,
                DIM,
                alpha,
                220.0,
            );
        }

        if s.costs_pages() > 1 {
            self.pager(s, ox + 294.0, oy + 360.0, 80.0, alpha, interactive)
        }

        if s.error.is_empty() && !models.is_empty() {
            let tokens = compact(total.tokens);
            let mut footer = format!("{tokens} tokens");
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
                    left_a(
                        &models[i].name,
                        ox + 20.0,
                        oy + 396.0,
                        11.0,
                        WHITE,
                        alpha * smoothstep(0.5, 1.0, hover),
                        320.0,
                    );
                }
            }
            left_a(
                &footer,
                ox + 20.0,
                oy + 396.0,
                11.0,
                DIM,
                footer_alpha,
                320.0,
            );
        }
    }
}
