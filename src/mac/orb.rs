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

pub(super) struct Orb {
    layers: Vec<Retained<CALayer>>,
    animation: Retained<CAKeyframeAnimation>,
    running: Cell<usize>,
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
        };
        orb.set_appearance(&view.effectiveAppearance());
        orb
    }

    // Swap only the shared image. The running contentsRect animation keeps
    // its frame and the reduced-motion layer stays on the first tile.
    pub fn set_appearance(&self, appearance: &NSAppearance) {
        let bytes: &[u8] = if draw::appearance_is_light(appearance) {
            include_bytes!("../../icons/orb-light.png")
        } else {
            include_bytes!("../../icons/orb.png")
        };
        let image = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(bytes))
            .expect("embedded orb atlas");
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
        let height = anim::rail_total_height(s);
        let row_origin = -height * 0.5 + anim::LIP + layout.header;
        let key = ns_string!("orb");
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for (i, layer) in self.layers.iter().enumerate() {
            if i < running && i >= previous {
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
            let y = row_origin + (slot as f64 + 0.5) * layout.row;
            let travel = a.travel(t, height);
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
