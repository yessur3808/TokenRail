//! The rail and its sliding detail tab share one fill, outline and blur mask.
use super::*;
use crate::anim::{Anim, CARD_WIDTH, rail_layout, smoothstep};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Shape {
    pub size: NSSize,
    pub shell: NSRect,
    reverse: bool,
    top_dock: bool,
    radius: f64,
    lip: f64,
    pub card: NSRect,
    pub reveal: f64,
}

impl Shape {
    pub fn new(s: &State, a: &Anim, size: NSSize) -> Self {
        let cy = size.height * 0.5;
        let w = a.shell_w.value.max(4.0);
        let layout = rail_layout(s);
        let open = a.card_open.value.clamp(0., 1.) * smoothstep(320., layout.width + 4., w);
        // As settings expand, the wider shell covers the retracting tab.
        // During a fold the tab stays attached to the moving left edge.
        let width = (CARD_WIDTH * open - (w - layout.width).max(0.)).max(0.);
        let reveal = width / CARD_WIDTH;
        let reverse = desktop::card_on_right(s.db.settings);
        let top_dock = s.db.settings.edge == Edge::Top;
        let y = cy + a.card_slot_y.value;
        let card = rect(
            if reverse {
                size.width
            } else {
                size.width - w - width
            },
            if top_dock { y.max(0.) } else { y },
            width,
            a.card_h.value,
        );
        Self {
            size,
            reverse,
            top_dock,
            shell: rect(
                size.width - w,
                cy + a.shell_top.value,
                w,
                a.shell_h.value.max(2.),
            ),
            radius: a.shell_r.value.max(0.),
            lip: a.shell_lip.value.max(0.),
            card,
            reveal,
        }
    }

    /// Trace the outside once. Separate rounded rectangles would leave
    /// gaps in the corners or a double tint where the glass overlaps.
    pub fn outline(self) -> Retained<NSBezierPath> {
        let x = self.shell.origin.x;
        let right = x + self.shell.size.width;
        let top = self.shell.origin.y;
        let bottom = top + self.shell.size.height;
        let r = self
            .radius
            .min(self.shell.size.height / 2.)
            .min(self.shell.size.width / 2.);
        let lip = self.lip.min(self.shell.size.width - r);
        let p = NSBezierPath::bezierPath();
        // Reflect only the outline around the shell center. The contents and
        // hit rectangles already use the physical card and shell rectangles.
        let pt = |px, py| NSPoint::new(if self.reverse { x + right - px } else { px }, py);
        // Vectors from a corner to its incoming and outgoing tangent points.
        let turn = |x: f64, y: f64, (ax, ay): (f64, f64), (bx, by): (f64, f64)| {
            const K: f64 = 1. - 0.55228475;
            p.lineToPoint(pt(x + ax, y + ay));
            p.curveToPoint_controlPoint1_controlPoint2(
                pt(x + bx, y + by),
                pt(x + K * ax, y + K * ay),
                pt(x + K * bx, y + K * by),
            );
        };
        if self.top_dock {
            p.moveToPoint(pt(right, top));
        } else {
            p.moveToPoint(pt(right, top - lip));
            turn(right, top, (0., -lip), (-lip, 0.));
        }
        if self.reveal > 0.005 {
            let left = x - self.card.size.width;
            // Grow tall cards out of short rails without exposing a thin
            // vertical strip on the first or last frames of the animation.
            let extend = smoothstep(0., 2. * r, self.card.size.width);
            let y = self.card.origin.y;
            let end = y + self.card.size.height;
            let y = y.min(bottom - r) + (top - y).max(0.) * (1. - extend);
            let end = end.max(top + r) - (end - bottom).max(0.) * (1. - extend);

            // Each shoulder can curve either way or disappear entirely
            // when the corresponding edges are flush.
            let radii = |gap: f64| {
                let bend = (gap.abs() * 0.5).min(r);
                let join = bend.min(self.card.size.width * 0.5);
                let outer = if gap.abs() < 0.001 {
                    r
                } else {
                    r.min(self.card.size.width - join)
                };
                (bend, join, outer)
            };
            let (bend, join, outer) = radii(y - top);
            if (y - top).abs() >= 0.001 {
                let dir = (y - top).signum();
                let bend = if self.top_dock { 0. } else { bend };
                turn(x, top, (bend, 0.), (0., dir * bend));
                turn(x, y, (0., -dir * join), (-join, 0.));
            }
            let outer = if self.top_dock && y <= top { 0. } else { outer };
            turn(left, y, (outer, 0.), (0., outer));
            let (bend, join, outer) = radii(bottom - end);
            turn(left, end, (0., -outer), (outer, 0.));
            if (bottom - end).abs() >= 0.001 {
                let dir = (bottom - end).signum();
                turn(x, end, (-join, 0.), (0., dir * join));
                turn(x, bottom, (0., -dir * bend), (bend, 0.));
            }
        } else {
            let upper = if self.top_dock { 0. } else { r };
            turn(x, top, (upper, 0.), (0., upper));
            turn(x, bottom, (0., -r), (r, 0.));
        }
        if self.top_dock {
            turn(right, bottom, (-r, 0.), (0., -r));
        } else {
            turn(right, bottom, (-lip, 0.), (0., lip));
        }
        p.closePath();
        p
    }

    fn mask(self) -> Retained<NSImage> {
        let mask = NSImage::initWithSize(NSImage::alloc(), self.size);
        #[allow(deprecated)]
        mask.lockFocusFlipped(true);
        NSColor::whiteColor().setFill();
        self.outline().fill();
        #[allow(deprecated)]
        mask.unlockFocus();
        mask
    }
}

pub(super) struct Glass {
    effect: Retained<NSVisualEffectView>,
    last: Cell<Option<Shape>>,
    tint: Cell<Tint>,
    pub reduced: Cell<bool>,
}

impl Glass {
    pub fn install(window: &Panel, rail: &Rail) -> Self {
        let frame = rail.bounds();
        let container = NSView::initWithFrame(NSView::alloc(rail.mtm()), frame);
        let effect =
            NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(rail.mtm()), frame);
        effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        effect.setMaterial(NSVisualEffectMaterial::Popover);
        effect.setState(NSVisualEffectState::Active);
        effect.setHidden(true);
        let resize = NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewHeightSizable;
        effect.setAutoresizingMask(resize);
        rail.setAutoresizingMask(resize);
        window.setContentView(Some(&container));
        container.addSubview(&effect);
        container.addSubview(rail);
        Self {
            effect,
            last: Cell::new(None),
            tint: Cell::new(Tint::System),
            reduced: Cell::new(
                NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceTransparency(),
            ),
        }
    }

    pub fn sync(&self, window: &NSWindow, s: &State, a: &Anim, size: NSSize) {
        let style = s.db.settings.appearance;
        // A nil appearance lets AppKit propagate live system changes to the
        // material, the drawing view and native text fields together.
        if self.tint.replace(style.tint) != style.tint {
            let appearance = match style.tint {
                Tint::System => None,
                Tint::Light => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
                Tint::Dark => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
            };
            window.setAppearance(appearance.as_deref());
        }
        let active = style.glass && style.blur > 0 && style.transparency > 0 && !self.reduced.get();
        if !active {
            self.effect.setHidden(true);
            return;
        }
        let mut shape = Shape::new(s, a, size);
        shape.size = window.frame().size;
        if self.last.replace(Some(shape)) != Some(shape) {
            self.effect.setMaskImage(Some(&shape.mask()));
        }
        // Mix the system backdrop with the clear window; keep the overlay
        // and all foreground drawing independent of the material strength.
        self.effect
            .setAlphaValue(f64::from(style.blur.min(100)) / 100.);
        self.effect.setHidden(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_and_rail_share_a_continuous_outline_during_hover_and_pin() {
        autoreleasepool(|_| {
            for count in [1, MAX_RAIL] {
                let mut s = State::default();
                s.db.settings.minimal = count > 1;
                s.db.settings.verbose = count == 1;
                for i in 0..count {
                    s.db.live.push(Model::new(format!("Model {i}")));
                }
                let mut a = Anim::at_dot();
                a.sync(&s);
                for _ in 0..150 {
                    a.step(1. / 120.);
                }
                for index in [0, count / 2, count - 1] {
                    s.hover = Some(index);
                    a.sync(&s);
                    for _ in 0..60 {
                        a.step(1. / 60.);
                        let (w, h) = a.required_canvas(&s);
                        let shape = Shape::new(&s, &a, NSSize::new(w, h));
                        let join = shape.shell.origin.x;
                        assert!((shape.card.origin.x + shape.card.size.width - join).abs() < 1e-6);
                        let path = shape.outline();
                        let middle = shape.card.origin.y + shape.card.size.height * 0.5;
                        for dx in [-1., 0., 1.] {
                            assert!(path.containsPoint(NSPoint::new(join + dx, middle)));
                        }
                    }
                    s.pin = s.hover.take();
                    a.sync(&s);
                    assert_eq!(a.card_open.target, 1.);
                }
            }
        });
    }
}
