//! AppKit display coordinates are bottom-up. Rail and card coordinates are top-down.
use super::*;
use objc2::rc::Weak;
use std::ffi::c_void;

#[derive(Clone, Copy, PartialEq)]
struct DisplayArea {
    id: u32,
    frame: NSRect,
    visible: NSRect,
}

fn screen_id(screen: &NSScreen) -> u32 {
    let description = screen.deviceDescription();
    description
        .objectForKey(ns_string!("NSScreenNumber"))
        .map_or(0, |number| unsafe { msg_send![&*number, unsignedIntValue] })
}

pub(super) fn screens(mtm: MainThreadMarker) -> Vec<(u32, String)> {
    let screens = NSScreen::screens(mtm);
    (0..screens.count())
        .map(|i| {
            let screen = screens.objectAtIndex(i);
            (screen_id(&screen), screen.localizedName().to_string())
        })
        .collect()
}

fn displays(mtm: MainThreadMarker) -> Vec<DisplayArea> {
    let screens = NSScreen::screens(mtm);
    (0..screens.count())
        .map(|i| {
            let screen = screens.objectAtIndex(i);
            DisplayArea {
                id: screen_id(&screen),
                frame: screen.frame(),
                visible: screen.visibleFrame(),
            }
        })
        .collect()
}

fn choose(
    areas: &[DisplayArea],
    mode: Monitors,
    preferred: u32,
    pointer: NSPoint,
) -> Option<DisplayArea> {
    areas
        .iter()
        .find(|area| match mode {
            Monitors::Primary => false,
            Monitors::Follow => {
                let r = area.frame;
                (r.origin.x..r.origin.x + r.size.width).contains(&pointer.x)
                    && (r.origin.y..r.origin.y + r.size.height).contains(&pointer.y)
            }
            Monitors::Preferred | Monitors::All => area.id == preferred,
        })
        .or_else(|| areas.first())
        .copied()
}

fn snap(r: NSRect, p: NSPoint) -> (Edge, u8) {
    let x = (p.x - r.origin.x).clamp(0., r.size.width);
    let y = (r.origin.y + r.size.height - p.y).clamp(0., r.size.height);
    let (edge, fraction) = if y < x.min(r.size.width - x) {
        (Edge::Top, x / r.size.width)
    } else {
        let edge = if x < r.size.width / 2. {
            Edge::Left
        } else {
            Edge::Right
        };
        (edge, y / r.size.height)
    };
    (edge, (fraction * 100.).round() as u8)
}

// Grow the detail card into the available space. Only the outline changes
// handedness; text, native fields and the orb use the same logical right edge.
pub(super) fn card_on_right(prefs: Settings) -> bool {
    prefs.edge == Edge::Left || (prefs.edge == Edge::Top && prefs.position < 50)
}

fn anchored(r: NSRect, prefs: Settings, size: NSSize, shell_w: f64) -> NSRect {
    let f = f64::from(prefs.position.min(100)) / 100.;
    let w = size.width.min(r.size.width);
    let h = size.height.min(r.size.height);
    let (x, y) = if prefs.edge == Edge::Top {
        let offset = if card_on_right(prefs) {
            0.
        } else {
            w - shell_w
        };
        (
            (r.size.width * f - shell_w * 0.5 - offset).round(),
            r.size.height - h,
        )
    } else {
        (
            if prefs.edge == Edge::Left {
                0.
            } else {
                r.size.width - w
            },
            (r.size.height * (1. - f) - h * 0.5).round(),
        )
    };
    rect(
        r.origin.x + x.clamp(0., r.size.width - w),
        r.origin.y + y.clamp(0., r.size.height - h),
        w,
        h,
    )
}

#[derive(Clone, Copy)]
struct Drag {
    start: NSPoint,
    click: Action,
    original: Option<DisplayArea>,
    target: Option<(DisplayArea, Edge, u8)>,
}

#[derive(Default)]
pub(super) struct Desktop {
    owner: Option<Weak<Rail>>,
    mirrors: RefCell<Vec<(Retained<Panel>, Retained<Rail>)>>,
    display: Cell<Option<DisplayArea>>,
    drag: Cell<Option<Drag>>,
    prefs: Cell<Settings>,
    poll: RefCell<Option<Retained<NSTimer>>>,
    shortcut: RefCell<Option<HotKey>>,
    updating: Cell<bool>,
    presented: Cell<bool>,
    entry: Cell<Option<Instant>>,
}

impl Desktop {
    pub(super) fn entering(&self) -> bool {
        self.entry.get().is_some()
    }

    pub(super) fn is_owner(&self) -> bool {
        self.owner.is_none()
    }
    pub(super) fn owner(&self) -> Option<Retained<Rail>> {
        self.owner.as_ref().and_then(Weak::load)
    }
    pub(super) fn dragging(&self) -> bool {
        self.drag.get().is_some()
    }
}

impl Rail {
    pub(super) fn canvas(&self) -> NSSize {
        let mut size = self.bounds().size;
        let prefs = self.ivars().state.borrow().db.settings;
        let a = self.ivars().anim.borrow();
        if card_on_right(prefs) {
            size.width = a.shell_w.value;
        }
        if prefs.edge == Edge::Top {
            size.height = -2. * a.shell_top.value;
        }
        size
    }

    pub(super) fn dock_frame(&self, mut size: NSSize) -> Option<NSRect> {
        let data = self.ivars();
        let desktop = &data.desktop;
        let display = desktop.display.get()?;
        let s = data.state.borrow();
        let a = data.anim.borrow();
        if s.db.settings.edge == Edge::Top {
            // Keep the upper edge still through the spring, including when
            // a tall detail card or Minimal floating gear unfolds beneath the rail.
            let shape = glass::Shape::new(&s, &a, self.canvas());
            let card_extra = if shape.reveal > 0.005 {
                anim::card_span(&s) * shape.reveal
            } else {
                0.0
            };
            size.width = (shape.shell.size.width + card_extra).ceil();
            size.height = shape.gear_bottom().ceil();
            if shape.reveal > 0.005 {
                size.height = size.height.max(
                    (shape.card.origin.y + shape.card.size.height + anim::card_shadow_pad(&s))
                        .ceil(),
                );
            }
        }
        Some(anchored(
            display.visible,
            s.db.settings,
            size,
            a.shell_w.value,
        ))
    }

    pub(super) fn begin_dock(&self, click: Action) {
        self.cancel_hide();
        self.ivars().desktop.drag.set(Some(Drag {
            start: NSEvent::mouseLocation(),
            click,
            original: self.ivars().desktop.display.get(),
            target: None,
        }));
    }

    pub(super) fn drag_dock(&self) {
        let desktop = &self.ivars().desktop;
        let Some(mut drag) = desktop.drag.get() else {
            return;
        };
        let p = NSEvent::mouseLocation();
        if drag.target.is_none() && (p.x - drag.start.x).hypot(p.y - drag.start.y) < 5. {
            return;
        }
        let areas = displays(self.mtm());
        let Some(area) = choose(&areas, Monitors::Follow, 0, p) else {
            return;
        };
        let (edge, position) = snap(area.visible, p);
        if drag.target == Some((area, edge, position)) {
            return;
        }
        drag.target = Some((area, edge, position));
        desktop.drag.set(Some(drag));
        desktop.display.set(Some(area));
        let mut s = self.ivars().state.borrow_mut();
        s.db.settings.edge = edge;
        s.db.settings.position = position;
        s.hover = None;
        drop(s);
        self.sync_anim_and_paint();
    }

    pub(super) fn end_dock(&self) {
        let desktop = &self.ivars().desktop;
        let Some(drag) = desktop.drag.take() else {
            return;
        };
        let owner = desktop.owner();
        let main = owner.as_deref().unwrap_or(self);
        let Some((area, edge, position)) = drag.target else {
            self.route_action(drag.click);
            return;
        };
        // Restore the identity of this panel before reconciling all displays.
        desktop.display.set(drag.original);
        let areas = displays(self.mtm());
        let result = storage::update(&directory(), |db| {
            let prefs = &mut db.settings;
            prefs.edge = edge;
            prefs.position = position;
            if prefs.monitors == Monitors::Preferred
                || (prefs.monitors == Monitors::Primary
                    && areas.first().is_some_and(|d| d.id != area.id))
            {
                prefs.monitors = Monitors::Preferred;
                prefs.monitor_id = area.id;
            }
            Ok(())
        });
        if let Err(e) = result {
            eprintln!("TokenRail: could not save dock position: {e}");
        }
        main.reload(false);
        main.sync_anim_and_paint();
        self.delay_hide(0.45);
    }

    fn on_rail(&self) -> bool {
        matches!(
            self.ivars().state.borrow().screen,
            Screen::Rail | Screen::Dot
        )
    }

    // A single settings editor follows the clicked display. Even when the
    // editor is already open, retain every field and its unsaved draft.
    pub(super) fn route_action(&self, action: Action) {
        if matches!(action, Action::Refresh | Action::Pin(_)) {
            self.action(action);
            return;
        }
        let Some(main) = self.ivars().desktop.owner() else {
            self.action(action);
            return;
        };
        main.ivars()
            .desktop
            .display
            .swap(&self.ivars().desktop.display);
        self.sync_window_frame(true);
        if main.on_rail() {
            main.action(action);
        } else {
            main.sync_window_frame(true);
        }
    }

    pub(super) fn expanded(&self) {
        let owner = self.ivars().desktop.owner();
        let main = owner.as_deref().unwrap_or(self);
        if main.on_rail() {
            feedback::refresh(&mut main.ivars().state.borrow_mut(), true);
            if owner.is_some() {
                self.ivars()
                    .state
                    .borrow_mut()
                    .insights
                    .clone_from(&main.ivars().state.borrow().insights);
            }
            main.sync_watcher();
            main.trigger_capture_sync();
        }
    }

    fn toggle_shortcut(&self) {
        if !self.on_rail() || self.ivars().desktop.dragging() {
            return;
        }
        self.sync_desktop(false);
        let pointer = NSEvent::mouseLocation();
        let replica = self
            .ivars()
            .desktop
            .mirrors
            .borrow()
            .iter()
            .find(|(_, rail)| {
                rail.ivars()
                    .desktop
                    .display
                    .get()
                    .is_some_and(|a| contains(a.frame, pointer.x, pointer.y))
            })
            .map(|(_, rail)| rail.clone());
        let rail = replica.as_deref().unwrap_or(self);
        if rail.ivars().desktop.dragging() || !rail.window().is_some_and(|w| w.isVisible()) {
            return;
        }
        rail.cancel_hide();
        if toggle(&mut rail.ivars().state.borrow_mut()) {
            rail.expanded();
        }
        rail.sync_anim_and_paint();
    }

    pub(super) fn can_dock(&self) -> bool {
        self.on_rail()
            && self
                .ivars()
                .desktop
                .owner()
                .is_none_or(|owner| owner.on_rail())
    }
}

impl Rail {
    // Only the original panel subscribes to notifications and owns timers
    // for usage, filesystem capture, monitor selection and the global key.
    pub(super) fn sync_desktop(&self, refresh: bool) {
        let data = self.ivars();
        let d = &data.desktop;
        if !d.is_owner() || d.dragging() || d.updating.get() {
            return;
        }
        if d.mirrors
            .borrow()
            .iter()
            .any(|(_, rail)| rail.ivars().desktop.dragging())
        {
            return;
        }
        let editing = !self.on_rail();
        let prefs = if editing && d.display.get().is_some() {
            d.prefs.get()
        } else {
            data.state.borrow().db.settings
        };
        let areas = displays(self.mtm());
        let previous = d.display.get();
        // Keep an editor on its display even when the pointer leaves it.
        let current = previous.map_or(0, |screen| screen.id);
        let (mode, id) = match prefs.monitors {
            Monitors::Follow if editing => (Monitors::Preferred, current),
            Monitors::All => (Monitors::All, current),
            mode => (mode, prefs.monitor_id),
        };
        let Some(area) = choose(&areas, mode, id, NSEvent::mouseLocation()) else {
            return;
        };
        d.updating.set(true);
        d.display.set(Some(area));
        self.configure_desktop(prefs);
        let hidden = prefs.focus_mode
            && presenting(
                NSApplication::sharedApplication(self.mtm()).currentSystemPresentationOptions(),
            );
        if previous != Some(area) {
            self.sync_window_frame(true);
        }
        if let Some(window) = self.window() {
            self.show_panel(&window, !hidden);
        }
        let others = areas
            .into_iter()
            .filter(|other| mode == Monitors::All && other.id != area.id);
        self.sync_mirrors(others, refresh, hidden);
        d.updating.set(false);
    }

    fn configure_desktop(&self, prefs: Settings) {
        let d = &self.ivars().desktop;
        let old = d.prefs.replace(prefs);
        if prefs.shortcut != old.shortcut {
            *d.shortcut.borrow_mut() = if prefs.shortcut {
                HotKey::register(self)
            } else {
                None
            };
        }
        let poll = prefs.focus_mode || prefs.monitors == Monitors::Follow;
        if poll && d.poll.borrow().is_none() {
            let timer = unsafe {
                NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                    0.4,
                    self,
                    sel!(desktopChanged:),
                    None,
                    true,
                )
            };
            timer.setTolerance(0.08);
            unsafe {
                NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
            }
            *d.poll.borrow_mut() = Some(timer);
        } else if !poll && let Some(timer) = d.poll.borrow_mut().take() {
            timer.invalidate();
        }
    }

    fn sync_mirrors(&self, areas: impl Iterator<Item = DisplayArea>, refresh: bool, hidden: bool) {
        let data = self.ivars();
        let mut mirrors = data.desktop.mirrors.borrow_mut();
        if mirrors.is_empty() && data.desktop.prefs.get().monitors != Monitors::All {
            return;
        }
        let mut unused = std::mem::take(&mut *mirrors);
        for area in areas {
            let slot = unused.iter().position(|(_, rail)| {
                rail.ivars()
                    .desktop
                    .display
                    .get()
                    .is_some_and(|d| d.id == area.id)
            });
            let (window, rail) = if let Some(index) = slot {
                unused.swap_remove(index)
            } else {
                let mut child = Data {
                    update: data.update.clone(),
                    ..Data::default()
                };
                child.desktop.owner = Some(Weak::new(self));
                child.state.get_mut().screen = Screen::Dot;
                new_panel(self.mtm(), child)
            };
            let child = rail.ivars();
            let changed = child.desktop.display.replace(Some(area)) != Some(area);
            if refresh || changed || child.last_write.get() != data.last_write.get() {
                if self.on_rail() || slot.is_none() {
                    copy_snapshot(child, data, slot.is_none());
                }
                child.anim.borrow_mut().reduce_motion = data.anim.borrow().reduce_motion;
                if let (Some(glass), Some(original)) = (child.glass.get(), data.glass.get()) {
                    glass.reduced.set(original.reduced.get());
                }
                rail.sync_anim_and_paint();
            }
            rail.show_panel(&window, !hidden);
            mirrors.push((window, rail));
        }
        for (window, rail) in unused {
            rail.cancel_hide();
            rail.stop_timer();
            window.orderOut(None);
        }
    }
}

// Hovering another row should not copy the entire usage ledger. Keep local
// pins attached to the same model when a reload changes the model order.
fn copy_snapshot(child: &Data, data: &Data, new: bool) {
    let source = data.state.borrow();
    let mut target = child.state.borrow_mut();
    let insights_changed = target.insights != source.insights;
    if new
        || insights_changed
        || child.last_write.get() != data.last_write.get()
        || target.day != source.day
        || child.last_write.get().iter().all(Option::is_none)
    {
        let retain = |idx: usize| {
            let old = target.db.models().get(idx)?;
            source
                .rail_visible()
                .find(|&i| source.db.models()[i].name == old.name)
        };
        (target.hover, target.pin) = (target.hover.and_then(retain), target.pin.and_then(retain));
        target.db.clone_from(&source.db);
        target.day = source.day;
        child.last_write.set(data.last_write.get());
    }
    target.active_agents = source.active_agents;
    if insights_changed {
        target.insights.clone_from(&source.insights);
    }
}

// Retain a pin across a shortcut fold. Never discard a settings draft.
fn toggle(s: &mut State) -> bool {
    s.screen = match s.screen {
        Screen::Dot => Screen::Rail,
        Screen::Rail => Screen::Dot,
        _ => return false,
    };
    s.hover = None;
    s.screen == Screen::Rail
}

// Animate only the contents inside the docked frame. Moving the window
// itself could make a sliver appear on an adjacent physical display.
const ENTRY_SECONDS: f64 = 0.17;
fn entry_pose(edge: Edge, elapsed: f64) -> (f64, NSPoint) {
    let t = (elapsed / ENTRY_SECONDS).clamp(0., 1.);
    let remaining = (1. - t).powi(3);
    let inset = 7. * remaining;
    // NSWindow's content view is unflipped. Moving its bounds origin
    // shifts the glass, rail, and every orb layer together in reverse.
    let origin = match edge {
        Edge::Left => NSPoint::new(inset, 0.),
        Edge::Right => NSPoint::new(-inset, 0.),
        Edge::Top => NSPoint::new(0., -inset),
    };
    (1. - remaining, origin)
}

impl Rail {
    fn show_panel(&self, window: &NSWindow, visible: bool) {
        let desktop = &self.ivars().desktop;
        if !visible {
            if window.isVisible() {
                window.orderOut(None);
            }
            if desktop.entry.take().is_some() {
                self.apply_entry(window, ENTRY_SECONDS);
            }
            return;
        }
        // App activation and Space changes can be delivered together. Never
        // fade a panel already in place or one on an unaffected display.
        if window.isVisible() && window.isOnActiveSpace() {
            return;
        }
        let returning = desktop.presented.replace(true);
        let animate = returning && !self.ivars().anim.borrow().reduce_motion;
        if animate {
            self.apply_entry(window, 0.);
            desktop.entry.set(Some(Instant::now()));
        }
        // Order without activating the app or changing the pin/editor state.
        window.orderFrontRegardless();
        if animate {
            self.start_or_stop_timer();
        }
    }

    fn apply_entry(&self, window: &NSWindow, elapsed: f64) {
        let edge = self.ivars().state.borrow().db.settings.edge;
        let (opacity, origin) = entry_pose(edge, elapsed);
        window.setAlphaValue(opacity);
        if let Some(container) = window.contentView() {
            container.setBoundsOrigin(origin);
        }
    }

    pub(super) fn advance_space_entry(&self, now: Instant) -> bool {
        let desktop = &self.ivars().desktop;
        let Some(start) = desktop.entry.get() else {
            return false;
        };
        let elapsed = if self.ivars().anim.borrow().reduce_motion {
            ENTRY_SECONDS
        } else {
            now.saturating_duration_since(start).as_secs_f64()
        };
        if let Some(window) = self.window() {
            self.apply_entry(&window, elapsed);
            if elapsed < ENTRY_SECONDS {
                return true;
            }
        }
        desktop.entry.set(None);
        false
    }
}

pub(super) fn presenting(flags: NSApplicationPresentationOptions) -> bool {
    use NSApplicationPresentationOptions as P;
    flags.intersects(P::FullScreen | P::HideMenuBar | P::HideDock)
}

// Carbon's public hot-key API receives only our registered chord. No key
// stream, event tap, Accessibility or Input Monitoring permission is needed.
#[repr(C)]
struct Pair(u32, u32);
type Handle = *mut c_void;
#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Handle;
    fn RegisterEventHotKey(
        key: u32,
        modifiers: u32,
        id: Pair,
        target: Handle,
        options: u32,
        out: *mut Handle,
    ) -> i32;
    fn UnregisterEventHotKey(key: Handle) -> i32;
    fn InstallEventHandler(
        target: Handle,
        callback: extern "C" fn(Handle, Handle, Handle) -> i32,
        count: u32,
        kind: *const Pair,
        data: Handle,
        out: *mut Handle,
    ) -> i32;
    fn RemoveEventHandler(handler: Handle) -> i32;
}

struct HotKey {
    key: Handle,
    handler: Handle,
}

impl HotKey {
    fn register(rail: &Rail) -> Option<Self> {
        extern "C" fn toggle(_: Handle, _: Handle, data: Handle) -> i32 {
            // The application event target dispatches on the main thread.
            // The owner retains the registration until the handler is removed.
            let rail = unsafe { &*data.cast::<Rail>() };
            rail.toggle_shortcut();
            0
        }
        let mut key = std::ptr::null_mut();
        let mut handler = std::ptr::null_mut();
        let pressed = Pair(u32::from_be_bytes(*b"keyb"), 5);
        let id = Pair(u32::from_be_bytes(*b"TRai"), 1);
        unsafe {
            let target = GetApplicationEventTarget();
            // kVK_ANSI_T, controlKey | optionKey
            let status = RegisterEventHotKey(0x11, (1 << 12) | (1 << 11), id, target, 0, &mut key);
            if status != 0 {
                eprintln!("TokenRail: Control+Option+T unavailable ({status})");
                return None;
            }
            let ptr = std::ptr::from_ref(rail).cast_mut().cast();
            if InstallEventHandler(target, toggle, 1, &pressed, ptr, &mut handler) != 0 {
                UnregisterEventHotKey(key);
                return None;
            }
        }
        Some(Self { key, handler })
    }
}
impl Drop for HotKey {
    fn drop(&mut self) {
        unsafe {
            UnregisterEventHotKey(self.key);
            RemoveEventHandler(self.handler);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_entry_eases_inward_and_finishes_exactly_at_the_dock() {
        for (edge, start) in [
            (Edge::Left, NSPoint::new(7., 0.)),
            (Edge::Right, NSPoint::new(-7., 0.)),
            (Edge::Top, NSPoint::new(0., -7.)),
        ] {
            assert_eq!(entry_pose(edge, 0.), (0., start));
            let mut previous = 0.;
            for frame in 1..=24 {
                let (alpha, origin) = entry_pose(edge, frame as f64 / 120.);
                assert!(alpha >= previous && alpha <= 1.);
                assert!((origin.x - start.x * (1. - alpha)).abs() < 1e-8);
                assert!((origin.y - start.y * (1. - alpha)).abs() < 1e-8);
                previous = alpha;
            }
            assert_eq!(entry_pose(edge, ENTRY_SECONDS), (1., NSPoint::ZERO));
            assert_eq!(entry_pose(edge, 1.), (1., NSPoint::ZERO));
        }
    }

    #[test]
    fn drag_snaps_to_nearest_supported_edge_in_screen_coordinates() {
        let r = rect(-1600., 100., 1600., 800.);
        for (x, y, edge, position) in [
            (-1599., 700., Edge::Left, 25),
            (-10., 300., Edge::Right, 75),
            (-1200., 925., Edge::Top, 25),
            (0., 90., Edge::Right, 100),
        ] {
            assert_eq!(snap(r, NSPoint::new(x, y)), (edge, position));
        }
    }

    #[test]
    fn placement_clamps_windows_and_keeps_top_anchor_when_card_opens() {
        let r = rect(-1200., -100., 1200., 800.);
        for edge in [Edge::Left, Edge::Right, Edge::Top] {
            for position in [0, 25, 50, 75, 100, 255] {
                let prefs = Settings {
                    edge,
                    position,
                    ..Settings::default()
                };
                let shell = anchored(r, prefs, NSSize::new(104., 256.), 104.);
                let card = anchored(r, prefs, NSSize::new(414., 256.), 104.);
                assert!(contains(r, card.origin.x, card.origin.y));
                assert!(contains(r, card.origin.x + 414., card.origin.y + 256.));
                if edge == Edge::Top {
                    assert_eq!(card.origin.y + 256., 700.);
                    let offset = if card_on_right(prefs) { 0. } else { 310. };
                    assert_eq!(shell.origin.x, card.origin.x + offset);
                } else {
                    assert_eq!(
                        card.origin.x,
                        if edge == Edge::Left { -1200. } else { -414. }
                    );
                }
            }
        }
        assert_eq!(
            anchored(r, Settings::default(), NSSize::new(36., 62.), 36.),
            rect(-36., 269., 36., 62.)
        );
        assert_eq!(
            anchored(r, Settings::default(), NSSize::new(2000., 1000.), 36.),
            r
        );
    }

    #[test]
    fn displays_follow_pointer_and_recover_after_hotplug() {
        let area = |id, x| {
            let frame = rect(x, 0., 1000., 800.);
            DisplayArea {
                id,
                frame,
                visible: frame,
            }
        };
        let both = [area(22, 0.), area(44, -1000.)];
        let pointer = NSPoint::new(-2., 100.);
        let pick = |areas: &[DisplayArea], mode| choose(areas, mode, 44, pointer).map(|a| a.id);
        assert_eq!(pick(&both, Monitors::Primary), Some(22));
        for mode in [Monitors::Preferred, Monitors::Follow, Monitors::All] {
            assert_eq!(pick(&both, mode), Some(44));
            assert_eq!(pick(&both[..1], mode), Some(22));
            assert_eq!(pick(&[], mode), None);
        }
    }

    #[test]
    fn mirrors_receive_fresh_insights_and_preserve_their_own_pins() {
        let owner = Data::default();
        let child = Data::default();
        {
            let mut s = owner.state.borrow_mut();
            s.db.live = vec![Model::new("A".into()), Model::new("B".into())];
            s.insights = serde_json::json!({"forecast":"sample"});
        }
        copy_snapshot(&child, &owner, true);
        child.state.borrow_mut().pin = Some(0);
        owner.state.borrow_mut().db.live.swap(0, 1);
        copy_snapshot(&child, &owner, false);
        assert_eq!(child.state.borrow().pin, Some(1));
        assert_eq!(child.state.borrow().insights["forecast"], "sample");
        assert!(owner.state.borrow().pin.is_none());
        assert!(child.watcher.borrow().is_none());
    }

    #[test]
    fn shortcut_folds_and_expands_without_discarding_pin_or_edit() {
        let mut s = State {
            hover: Some(1),
            pin: Some(2),
            ..State::default()
        };
        assert!(!toggle(&mut s));
        assert_eq!(s.screen, Screen::Dot);
        assert!(s.hover.is_none());
        assert!(toggle(&mut s));
        assert_eq!(s.screen, Screen::Rail);
        assert_eq!(s.pin, Some(2));
        s.screen = Screen::Edit(Some(2));
        assert!(!toggle(&mut s));
        assert_eq!(s.screen, Screen::Edit(Some(2)));
    }

    #[test]
    fn presentation_hides_but_normal_dock_autohide_does_not() {
        use NSApplicationPresentationOptions as P;
        assert!(presenting(P::FullScreen));
        assert!(presenting(P::HideMenuBar | P::HideDock));
        assert!(!presenting(P::AutoHideDock | P::AutoHideMenuBar));
        assert!(!presenting(P::empty()));
    }

    #[test]
    fn card_and_shell_meet_on_both_sides_and_at_top() {
        autoreleasepool(|_| {
            for minimal in [false, true] {
                for (edge, position) in [
                    (Edge::Left, 50),
                    (Edge::Right, 50),
                    (Edge::Top, 20),
                    (Edge::Top, 80),
                ] {
                    let mut s = State::default();
                    s.db.settings.minimal = minimal;
                    s.db.settings.edge = edge;
                    s.db.settings.position = position;
                    s.db.settings.verbose = true;
                    s.db.live.push(Model::new("Fixture".into()));
                    s.hover = Some(0);
                    let mut a = Anim::at_dot();
                    a.sync(&s);
                    for _ in 0..180 {
                        a.step(1. / 60.);
                    }
                    let (w, h) = a.required_canvas(&s);
                    let reverse = card_on_right(s.db.settings);
                    let size = NSSize::new(
                        if reverse { a.shell_w.value } else { w },
                        if edge == Edge::Top {
                            -2. * a.shell_top.value
                        } else {
                            h
                        },
                    );
                    let shape = glass::Shape::new(&s, &a, size);
                    assert!(shape.card.origin.x >= 0. && shape.card.origin.y >= 0.);
                    if edge == Edge::Top {
                        assert_eq!(shape.shell.origin.y, 0.);
                    }
                    let path = shape.outline();
                    if minimal {
                        // Floating Minimal popover points its callout arrow toward the shell.
                        let tip_x = if reverse {
                            shape.card.origin.x - shape.arrow_w * 0.5
                        } else {
                            shape.card.origin.x + shape.card.size.width + shape.arrow_w * 0.5
                        };
                        assert!(path.containsPoint(NSPoint::new(tip_x, shape.arrow_y)));
                    } else {
                        let x = if reverse {
                            shape.card.origin.x
                        } else {
                            shape.shell.origin.x
                        };
                        for dx in [-1., 0., 1.] {
                            assert!(path.containsPoint(NSPoint::new(x + dx, size.height * 0.5)));
                        }
                    }
                }
            }
        });
    }
}
