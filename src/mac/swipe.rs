//! Local horizontal navigation for the settings panel. Keep the target
//! chosen at gesture-begin, even when the pointer crosses the header.
use super::*;
use anim::{SETTINGS_WIDTH as WIDTH, Spring};

#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Tabs,
    Pages,
}

fn zone(s: &State, y: f64) -> Option<Zone> {
    if !(0.0..FOOTER_DIVIDER_Y).contains(&y) {
        return None;
    }
    match s.screen {
        Screen::Dot | Screen::Rail | Screen::Edit(_) => None,
        Screen::Models | Screen::Costs if y >= TAB_BAR_Y + TAB_BAR_H && s.costs_pages() > 1 => {
            Some(Zone::Pages)
        }
        _ => Some(Zone::Tabs),
    }
}

const TABS: [(Screen, SettingsPanel); 6] = [
    (Screen::Sidebar, SettingsPanel::Rail),
    (Screen::Models, SettingsPanel::Rail),
    (Screen::Costs, SettingsPanel::Rail),
    (Screen::Style, SettingsPanel::Rail),
    (Screen::Sidebar, SettingsPanel::Desktop),
    (Screen::Sidebar, SettingsPanel::Insights),
];

#[derive(Clone, Copy, PartialEq)]
struct Destination {
    zone: Zone,
    step: isize,
}

impl Destination {
    fn action(self, s: &State) -> Option<Action> {
        if self.zone == Zone::Pages {
            return Some(Action::Page(self.step));
        }
        let index = TABS.iter().position(|t| *t == (s.screen, s.panel))?;
        let &(screen, panel) = TABS.get(index.checked_add_signed(self.step)?)?;
        Some(match (screen, panel) {
            (Screen::Models, _) => Action::Models,
            (Screen::Costs, _) => Action::Costs,
            (Screen::Style, _) => Action::Style,
            (_, SettingsPanel::Rail) => Action::Sidebar,
            (_, p) => Action::Panel(p),
        })
    }
}

// Prepare a snapshot on direction changes only. Never mutate the live draft
// during tracking, even if a drag reverses or the system cancels the gesture.
pub(super) struct Preview {
    destination: Destination,
    pub state: State,
    pub anim: Anim,
}

impl Preview {
    pub(super) fn paging(&self) -> bool {
        self.destination.zone == Zone::Pages
    }

    fn new(s: &State, destination: Destination, action: Option<Action>) -> Box<Self> {
        let mut state = s.clone();
        if let Some(action) = action {
            state.navigate(action);
        }
        let mut anim = Anim::at_dot();
        anim.sync(&state);
        anim.page_swap.snap(1.);
        Box::new(Self {
            state,
            anim,
            destination,
        })
    }
}

impl State {
    // Shared by clicks and previews so both use the same tab order and paging.
    pub(super) fn navigate(&mut self, action: Action) {
        if let Action::Page(dir) = action {
            self.change_page(dir);
            return;
        }
        if self.cursor_filter {
            self.cursor_filter = false;
            self.costs_page = 0;
        }
        if let Action::Panel(panel) = action {
            self.panel = if self.panel == panel {
                SettingsPanel::Rail
            } else {
                panel
            };
            self.screen = Screen::Sidebar;
            return;
        }
        self.panel = SettingsPanel::Rail;
        self.screen = match action {
            Action::Models => Screen::Models,
            Action::Style => Screen::Style,
            Action::Costs => Screen::Costs,
            Action::Sidebar => Screen::Sidebar,
            _ => unreachable!(),
        };
    }
}

struct Drag {
    zone: Zone,
    x: f64,
    y: f64,
    last: f64,
    speed: f64,
    horizontal: bool,
    origin: f64,
}

pub(super) struct Swipe {
    drag: Option<Drag>,
    offset: Spring,
    other: Option<Box<Preview>>,
    last_wheel: Option<f64>,
}

impl Default for Swipe {
    fn default() -> Self {
        Self {
            drag: None,
            offset: Spring::new(0., 0.22, 1., 0.18),
            other: None,
            last_wheel: None,
        }
    }
}

impl Swipe {
    pub(super) fn visuals(&self) -> (f64, Option<&Preview>) {
        (
            self.offset.value.clamp(-WIDTH, WIDTH),
            self.other.as_deref(),
        )
    }
    pub(super) fn settling(&self) -> bool {
        !self.offset.is_settled()
    }
    pub(super) fn step(&mut self, dt: f64) -> bool {
        let active = self.offset.step(dt);
        if self.offset.value == 0. && self.drag.is_none() {
            self.other = None;
        }
        active
    }
    fn begin(&mut self, s: &State, y: f64, time: f64) {
        self.drag = zone(s, y).map(|zone| Drag {
            zone,
            x: 0.,
            y: 0.,
            last: time,
            speed: 0.,
            horizontal: false,
            origin: 0.,
        });
    }

    fn update(&mut self, s: &State, dx: f64, dy: f64, time: f64) {
        let Some(d) = self.drag.as_mut() else { return };
        if dx == 0. && dy == 0. {
            return;
        }
        d.x += dx;
        d.y += dy;
        if !d.horizontal {
            if d.y.abs() >= 6. && d.y.abs() > d.x.abs() {
                self.drag = None;
                return;
            }
            if d.x.abs() < 5. || d.x.abs() < d.y.abs() * 1.3 {
                return;
            }
            d.horizontal = true;
            // A new swipe can catch the settling slide. Never transfer a
            // half-finished tab transition into a list or vice versa.
            if self
                .other
                .as_ref()
                .is_some_and(|p| p.destination.zone == d.zone)
            {
                d.origin = self.offset.value;
            }
        }
        let elapsed = time - d.last;
        d.speed = if elapsed > 0.10 {
            0.
        } else {
            let sample = dx / elapsed.clamp(1. / 120., 0.1);
            0.35 * d.speed + 0.65 * sample
        };
        d.last = time;
        let x = d.origin + d.x;
        let dest = Destination {
            zone: d.zone,
            step: if x < 0. { 1 } else { -1 },
        };
        if let Some(action) = dest.action(s) {
            if self.other.as_ref().is_none_or(|p| p.destination != dest) {
                self.other = Some(Preview::new(s, dest, Some(action)));
            }
            self.offset.snap(x.clamp(-WIDTH, WIDTH));
        } else {
            self.other = None;
            self.offset.snap((x * 0.18).clamp(-22., 22.));
        }
    }

    fn finish(&mut self, s: &State, time: f64, cancel: bool, reduced: bool) -> Option<Action> {
        let d = self.drag.take().filter(|d| d.horizontal)?;
        let x = self.offset.value;
        let v = if time - d.last > 0.095 || cancel {
            0.
        } else {
            d.speed
        };
        let far = x.abs() >= WIDTH * 0.34;
        let flick = x.abs() >= 24. && v * x.signum() > 520.;
        let mut action = None;
        if !cancel
            && d.x.signum() == x.signum()
            && (far || flick)
            && let Some(other) = self.other.as_ref()
        {
            let dest = other.destination;
            action = dest.action(s);
            let back = Destination {
                step: -dest.step,
                ..dest
            };
            self.other = Some(Preview::new(s, back, None));
            self.offset.snap(x + dest.step as f64 * WIDTH);
        }
        if reduced || self.offset.value.abs() < 0.2 {
            self.offset.snap(0.);
            self.other = None;
        } else {
            self.offset.set_target(0., 0.22, 1.);
            // Keep release velocity directed at the chosen endpoint.
            self.offset.velocity = -self.offset.value.signum()
                * (-v * self.offset.value.signum()).clamp(0., self.offset.value.abs() * 22.);
        }
        action
    }

    // Legacy swipeWithEvent and horizontal wheels have no tracking phase.
    fn discrete(
        &mut self,
        s: &State,
        y: f64,
        step: isize,
        time: f64,
        reduced: bool,
    ) -> Option<Action> {
        let zone = zone(s, y)?;
        if self
            .last_wheel
            .replace(time)
            .is_some_and(|t| time - t < 0.20)
        {
            return None;
        }
        let dest = Destination { zone, step };
        let action = dest.action(s)?;
        self.drag = None;
        if !reduced {
            self.other = Some(Preview::new(
                s,
                Destination {
                    step: -step,
                    ..dest
                },
                None,
            ));
            self.offset.snap(step as f64 * WIDTH);
            self.offset.set_target(0., 0.22, 1.);
        } else {
            self.offset.snap(0.);
            self.other = None;
        }
        Some(action)
    }
}

impl Rail {
    pub(super) fn settings_gesture(&self, event: &NSEvent, discrete: bool) {
        let data = self.ivars();
        if data.drag.get().is_some() || data.desktop.dragging() {
            return;
        }
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let y = p.y - self.canvas().height * 0.5 + anim::SETTINGS_ORIGIN;
        let time = event.timestamp();
        let reduced = data.anim.borrow().reduce_motion;
        let action = {
            let s = data.state.borrow();
            let mut swipe = data.swipe.borrow_mut();
            if discrete {
                // AppKit represents a left swipe as +1 in swipeWithEvent:.
                if event.deltaX() == 0. {
                    return;
                }
                swipe.discrete(
                    &s,
                    y,
                    if event.deltaX() > 0. { 1 } else { -1 },
                    time,
                    reduced,
                )
            } else {
                if !event.momentumPhase().is_empty() {
                    return;
                }
                let phase = event.phase();
                let (x, dy) = (event.scrollingDeltaX(), event.scrollingDeltaY());
                if phase.is_empty() {
                    if x == 0. || x.abs() < dy.abs() * 1.3 {
                        return;
                    }
                    swipe.discrete(&s, y, if x < 0. { 1 } else { -1 }, time, reduced)
                } else {
                    if phase.contains(NSEventPhase::Began) {
                        swipe.begin(&s, y, time);
                    }
                    if swipe.drag.is_none() {
                        return;
                    }
                    swipe.update(&s, x, dy, time);
                    if phase.intersects(NSEventPhase::Ended | NSEventPhase::Cancelled) {
                        swipe.finish(&s, time, phase.contains(NSEventPhase::Cancelled), reduced)
                    } else {
                        None
                    }
                }
            }
        };
        if let Some(action) = action {
            self.action(action);
            // The interactive slide already covers the screen and page change.
            let mut a = data.anim.borrow_mut();
            a.settings_prev = None;
            a.settings_swap.snap(1.);
            a.page_swap.snap(1.);
            let tab = a.tab_pos.target;
            a.tab_pos.snap(tab);
        }
        self.setNeedsDisplay(true);
        self.start_or_stop_timer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(screen: Screen) -> State {
        let mut s = State {
            screen,
            ..Default::default()
        };
        s.db.live = (0..13).map(|n| Model::new(format!("Test {n}"))).collect();
        s
    }

    fn settle(swipe: &mut Swipe) {
        for _ in 0..120 {
            if !swipe.step(1. / 120.) {
                break;
            }
        }
        assert_eq!(swipe.visuals().0, 0.);
        assert!(swipe.visuals().1.is_none());
        assert!(!swipe.settling());
    }

    #[test]
    fn header_traverses_each_tab_in_both_directions_without_mutating_the_draft() {
        let mut s = settings(Screen::Sidebar);
        s.db.settings.compact = true;
        s.db.live[2].set_hidden(true);
        s.costs_page = 1;
        let mut sw = Swipe::default();
        for step in [1, -1] {
            for _ in 1..TABS.len() {
                let index = TABS.iter().position(|t| *t == (s.screen, s.panel)).unwrap();
                sw.begin(&s, 60., 0.);
                sw.update(&s, -step as f64 * 198., 1., 0.22);
                let preview = sw.visuals().1.unwrap();
                let next = TABS[index.checked_add_signed(step).unwrap()];
                assert!((preview.state.screen, preview.state.panel) == next);
                assert!((s.screen, s.panel) == TABS[index]);
                let action = sw.finish(&s, 0.26, false, false).unwrap();
                s.navigate(action);
                assert!((s.screen, s.panel) == next);
                assert_eq!(s.costs_page, 1);
                assert!(s.db.settings.compact && s.db.live[2].hidden());
                settle(&mut sw);
            }
            sw.begin(&s, 60., 0.);
            sw.update(&s, -step as f64 * 175., 0., 0.04);
            assert!(sw.visuals().0.abs() < 24.);
            assert!(sw.finish(&s, 0.05, false, false).is_none());
            settle(&mut sw);
        }
    }

    #[test]
    fn list_and_header_route_independently_and_use_the_same_page_as_clicks() {
        for screen in [Screen::Models, Screen::Costs] {
            let mut s = settings(screen);
            let mut sw = Swipe::default();
            sw.begin(&s, 210., 0.);
            sw.update(&s, -39., 0., 0.025);
            assert_eq!(sw.visuals().0, -39.);
            assert_eq!(sw.visuals().1.unwrap().state.costs_page, 1);
            let action = sw.finish(&s, 0.03, false, false).unwrap();
            s.navigate(action);
            assert_eq!(s.screen, screen);
            assert_eq!(s.costs_page, 1);
            assert!(sw.finish(&s, 0.04, false, false).is_none());
            settle(&mut sw);
            sw.begin(&s, 60., 1.);
            sw.update(&s, -245., 0., 1.3);
            s.navigate(sw.finish(&s, 1.4, false, true).unwrap());
            assert_ne!(s.screen, screen);
            assert_eq!(s.costs_page, 1);
            assert_eq!(sw.visuals().0, 0.);
        }
    }

    #[test]
    fn scrolling_cancellation_reversal_and_wheel_bursts_are_safe() {
        let s = settings(Screen::Models);
        let mut sw = Swipe::default();
        sw.begin(&s, 257., 0.);
        sw.update(&s, -3., 13., 0.01);
        sw.update(&s, -194., 3., 0.03);
        assert!(sw.finish(&s, 0.04, false, false).is_none());
        sw.begin(&s, 200., 1.);
        sw.update(&s, -232., 2., 1.08);
        assert!(sw.finish(&s, 1.09, true, false).is_none());
        settle(&mut sw);
        sw.begin(&s, 260., 2.);
        sw.update(&s, -47., 2., 2.05);
        assert!(sw.finish(&s, 2.3, false, false).is_none());
        settle(&mut sw);
        sw.begin(&s, 260., 3.);
        sw.update(&s, -85., 2., 3.04);
        sw.update(&s, 261., 2., 3.2);
        assert!(matches!(
            sw.finish(&s, 3.25, false, true),
            Some(Action::Page(-1))
        ));
        assert!(matches!(
            sw.discrete(&s, 210., 1, 4., false),
            Some(Action::Page(1))
        ));
        assert!(sw.discrete(&s, 210., 1, 4.03, false).is_none());
        settle(&mut sw);
        assert!(matches!(
            sw.discrete(&s, 60., 1, 4.6, true),
            Some(Action::Costs)
        ));
    }

    #[test]
    fn interrupting_a_tab_slide_does_not_carry_displacement_into_rows() {
        let mut s = settings(Screen::Sidebar);
        let mut sw = Swipe::default();
        sw.begin(&s, 60., 0.);
        sw.update(&s, -142., 0., 0.2);
        s.navigate(sw.finish(&s, 0.24, false, false).unwrap());
        assert_eq!(s.screen, Screen::Models);
        assert!(sw.settling());
        sw.begin(&s, 210., 0.25);
        sw.update(&s, 15., 0., 0.28);
        assert_eq!(sw.visuals().0, 15.);
        assert!(sw.finish(&s, 0.3, false, false).is_none());
        settle(&mut sw);
        assert_eq!(s.costs_page, 0);
    }

    #[test]
    fn editors_footer_and_rail_do_not_navigate() {
        for screen in [
            Screen::Dot,
            Screen::Rail,
            Screen::Edit(None),
            Screen::Edit(Some(1)),
        ] {
            assert!(zone(&settings(screen), 55.).is_none());
        }
        let mut s = settings(Screen::Models);
        assert!(zone(&s, 490.).is_none());
        s.db.live.truncate(3);
        assert!(zone(&s, 200.) == Some(Zone::Tabs));
    }
}
