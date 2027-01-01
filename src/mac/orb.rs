//! The folded orb and the strands that unfold into model rings. Core Animation advances
//! the atlas independently of TokenRail's on-demand layout and drawing.
use super::*;
use objc2_quartz_core::{
    CAKeyframeAnimation, CALayer, CAMediaTiming, CATransaction, kCAAnimationDiscrete,
};

const COLUMNS: usize = 12;
const ROWS: usize = 10;
const SIZE: f64 = 28.0;

// Spread the drawing over the slow end of the spring. Derive this from
// position alone so interrupting a hover retraces the same geometry.
pub(super) fn trace_phase(progress: f64) -> f64 {
    (1.21 - 1.38 * (1. - progress).max(0.).sqrt()).clamp(0., 1.)
}

fn tile(i: usize) -> NSRect {
    let w = 1.0 / COLUMNS as f64;
    let h = 1.0 / ROWS as f64;
    rect((i % COLUMNS) as f64 * w, (i / COLUMNS) as f64 * h, w, h)
}

// Use the most constrained visible meter. A token-only reading has no
// capacity denominator, so it cannot drive the warning state.
fn pressure(s: &State) -> usize {
    if !s.db.settings.smart_orb {
        return 0;
    }
    let peak = s
        .rail_visible()
        .map(|idx| s.rail_summary(idx))
        .filter(|r| r.limit_label().is_some())
        .map(|r| r.fraction())
        .fold(0., f64::max);
    [0.75, 0.90, 1.0].into_iter().filter(|v| peak >= *v).count()
}

pub(super) struct Orb {
    layers: Vec<Retained<CALayer>>,
    animation: Retained<CAKeyframeAnimation>,
    running: Cell<usize>,
    level: Cell<usize>,
    light: Cell<bool>,
}

impl Orb {
    pub fn attach(view: &Rail) -> Self {
        view.setWantsLayer(true);
        let root = view.layer().expect("layer-backed rail");
        let layers = (0..MAX_RAIL)
            .map(|_| {
                let layer = CALayer::layer();
                layer.setContentsRect(tile(0));
                layer.setOpacity(0.0);
                root.addSublayer(&layer);
                layer
            })
            .collect();
        let animation = CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!("contentsRect")));
        let frames = (0..COLUMNS * ROWS)
            .map(|i| NSValue::new(tile(i)))
            .collect::<Vec<_>>();
        let values = NSArray::from_retained_slice(&frames);
        // NSImage supplies Core Animation-compatible contents. The keyframes
        // are all NSValues boxing a CGRect, the type of CALayer.contentsRect.
        unsafe {
            animation.setValues(Some(values.cast_unchecked()));
            animation.setCalculationMode(kCAAnimationDiscrete);
        }
        animation.setDuration(4.0);
        animation.setRepeatCount(f32::INFINITY);
        let orb = Self {
            layers,
            animation,
            running: Cell::new(0),
            level: Cell::new(0),
            light: Cell::new(false),
        };
        orb.set_appearance(&view.effectiveAppearance());
        orb
    }

    // Swap only the shared image. The running contentsRect animation keeps
    // its frame and the reduced-motion layer stays on the first tile.
    pub fn set_appearance(&self, appearance: &NSAppearance) {
        self.light.set(draw::appearance_is_light(appearance));
        self.palette();
    }

    fn palette(&self) {
        let bytes: &[u8] = if self.light.get() {
            include_bytes!("../../icons/orb-light.png")
        } else {
            include_bytes!("../../icons/orb.png")
        };
        // Tint the atlas once at a threshold crossing. SourceAtop preserves
        // the transparent gaps and the edges of the individual strands.
        let bitmap =
            NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(bytes))
                .expect("embedded orb atlas");
        let size = bitmap.size();
        let level = self.level.get();
        if level > 0
            && let Some(ctx) = NSGraphicsContext::graphicsContextWithBitmapImageRep(&bitmap)
        {
            let (red, green, blue, amount) = match (self.light.get(), level) {
                (true, 1) => (0.37, 0.06, 0.8, 0.28),
                (true, 2) => (0.72, 0.02, 0.48, 0.43),
                (true, _) => (0.76, 0.03, 0.24, 0.58),
                (false, 1) => (0.70, 0.32, 1.0, 0.28),
                (false, 2) => (1.0, 0.26, 0.72, 0.43),
                (false, _) => (1.0, 0.23, 0.40, 0.58),
            };
            NSGraphicsContext::saveGraphicsState_class();
            NSGraphicsContext::setCurrentContext(Some(&ctx));
            NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, amount).setFill();
            NSRectFillUsingOperation(
                rect(
                    0.,
                    0.,
                    bitmap.pixelsWide() as f64,
                    bitmap.pixelsHigh() as f64,
                ),
                NSCompositingOperation::SourceAtop,
            );
            NSGraphicsContext::restoreGraphicsState_class();
        }
        let image = NSImage::initWithSize(NSImage::alloc(), size);
        image.addRepresentation(&bitmap);
        let contents = image.layerContentsForContentsScale(1.0);
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for layer in &self.layers {
            // NSImage supplies Core Animation-compatible contents.
            unsafe {
                layer.setContents(Some(&contents));
            }
        }
        CATransaction::commit();
    }

    pub fn sync(&self, size: NSSize, s: &State, a: &anim::Anim) {
        let layout = anim::rail_layout(s);
        let count = s.rail_visible().count();
        let folded = a.dot_alpha.value.clamp(0., 1.);
        let at_rest = folded >= 0.999;
        let to_settings = !matches!(s.screen, Screen::Dot | Screen::Rail);
        let visible = if folded <= 0.001 {
            0
        } else if at_rest || a.reduce_motion || to_settings {
            1
        } else {
            count.max(1)
        };
        let running = if a.reduce_motion { 0 } else { visible };
        let previous = self.running.replace(running);
        if visible == 0 && previous == 0 && self.layers[0].opacity() == 0. {
            return;
        }
        let level = pressure(s);
        let changed = self.level.replace(level) != level;
        if changed {
            self.palette();
            self.animation.setDuration([4.0, 3.65, 3.25, 2.95][level]);
        }
        let pill_h = anim::rail_pill_height(s);
        let row_origin = -pill_h * 0.5 + layout.header;
        let minimal_pill = anim::is_minimal_pill(s.db.settings);
        let key = ns_string!("orb");
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for (i, layer) in self.layers.iter().enumerate() {
            if i < running && (i >= previous || changed) {
                layer.addAnimation_forKey(&self.animation, Some(key));
            }
            if i >= running && i < previous {
                layer.removeAnimationForKey(key);
            }
            if i >= visible {
                if layer.opacity() != 0. {
                    layer.setOpacity(0.);
                }
                continue;
            }
            // Keep the original filament near the center. The others emerge
            // from it and share the exact row positions used by the rail.
            let slot = (i + count / 2) % count.max(1);
            let t = if to_settings || count == 0 {
                0.
            } else {
                a.unfold(slot, count)
            };
            let y = row_origin + (slot as f64 + 0.5) * layout.row
                - if minimal_pill { 9.0 } else { 0.0 };
            let travel = a.travel(t, pill_h);
            let radius = SIZE * 0.5 + 5.0 * anim::smoothstep(0., 0.47, t);
            let x = size.width - a.ring_offset(s, travel);
            let cy = size.height * 0.5 + y * travel;
            let opacity = if count == 0 || to_settings {
                a.effective_dot_alpha()
            } else {
                let emerge = if i == 0 {
                    1.
                } else {
                    anim::smoothstep(0.16, 0.40, t)
                };
                emerge * anim::smoothstep(0.30, 0.02, trace_phase(t))
            };
            layer.setFrame(rect(x - radius, cy - radius, 2. * radius, 2. * radius));
            layer.setOpacity(opacity as f32);
        }
        CATransaction::commit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_colors_use_only_visible_limits() {
        let mut s = State {
            day: 10,
            ..State::default()
        };
        let mut m = Model::new("Fixture".into());
        m.token_cap = 100;
        m.daily = 0.;
        m.days.insert(10, crate::usage::Usage::default());
        s.db.live.push(m);
        for (input, expected) in [(74, 0), (75, 1), (90, 2), (105, 3)] {
            s.db.live[0].days.get_mut(&10).unwrap().input = input;
            assert_eq!(pressure(&s), expected);
        }
        s.db.settings.smart_orb = false;
        assert_eq!(pressure(&s), 0);
        s.db.settings.smart_orb = true;
        s.db.live[0].set_hidden(true);
        assert_eq!(pressure(&s), 0);
        s.db.live[0].set_hidden(false);
        s.db.live[0].token_cap = 0;
        assert_eq!(pressure(&s), 0);
    }

    #[test]
    fn both_orb_palettes_have_the_same_frame_grid() {
        autoreleasepool(|_| {
            for bytes in [
                include_bytes!("../../icons/orb.png").as_slice(),
                include_bytes!("../../icons/orb-light.png").as_slice(),
            ] {
                let image =
                    NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes)).unwrap();
                let size = image.size();
                let edge = size.width / COLUMNS as f64;
                assert!(edge >= SIZE && edge.fract() == 0.);
                assert_eq!(size.height, ROWS as f64 * edge);
            }
        });
    }

    #[test]
    fn folded_motion_respects_accessibility_and_stops_on_expansion() {
        autoreleasepool(|_| {
            let orb = Orb {
                layers: vec![CALayer::layer()],
                animation: CAKeyframeAnimation::animationWithKeyPath(Some(ns_string!(
                    "contentsRect"
                ))),
                running: Cell::new(0),
                level: Cell::new(0),
                light: Cell::new(false),
            };
            let size = NSSize::new(anim::HANDLE_WIDTH, anim::HANDLE_CANVAS);
            let mut a = anim::Anim::at_dot();
            let s = State::default();
            a.reduce_motion = true;
            orb.sync(size, &s, &a);
            assert_eq!(orb.layers[0].opacity(), 1.);
            assert_eq!(orb.running.get(), 0);
            a.reduce_motion = false;
            orb.sync(size, &s, &a);
            assert_eq!(orb.running.get(), 1);
            a.dot_alpha.snap(0.);
            orb.sync(size, &s, &a);
            assert_eq!(orb.layers[0].opacity(), 0.);
            assert_eq!(orb.running.get(), 0);
        });
    }
}
