//! Critically-damped and softly-cushioned spring animation engine.
//!
//! Runs strictly on-demand: once all springs converge within epsilon, `is_idle()`
//! returns `true` and the AppKit layer invalidates its timer so idle CPU is 0.0%.

use crate::{
    model::MAX_RAIL,
    state::{COSTS_PER_PAGE, Screen, State},
};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f64,
    pub velocity: f64,
    pub target: f64,
    pub response: f64,
    pub damping: f64,
    pub eps: f64,
}

impl Spring {
    pub fn new(initial: f64, response: f64, damping: f64, eps: f64) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            response,
            damping,
            eps,
        }
    }

    pub fn snap(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn set_target(&mut self, target: f64, response: f64, damping: f64) {
        self.target = target;
        self.response = response;
        self.damping = damping;
    }

    pub fn is_settled(&self) -> bool {
        let eps_v = (self.eps * 6.0).max(0.006);
        (self.value - self.target).abs() <= self.eps && self.velocity.abs() <= eps_v
    }

    /// Sub-stepped semi-implicit Euler integration for unconditional stability.
    pub fn step(&mut self, dt: f64) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }
        let dt = dt.clamp(1.0 / 240.0, 1.0 / 24.0);
        let sub = 12;
        let h = dt / sub as f64;
        let omega = TAU / self.response.max(0.04);
        let k = omega * omega;
        let c = 2.0 * self.damping.clamp(0.4, 1.5) * omega;

        for _ in 0..sub {
            let accel = k * (self.target - self.value) - c * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
        true
    }
}

/// C2-continuous quintic smootherstep for imperceptibly soft fade and reveal ramps.
pub fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    if (edge1 - edge0).abs() < 1e-9 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

// Drawing, pointer routing and window sizing share these point coordinates.
pub const RAIL_WIDTH: f64 = 246.0;
#[cfg(target_os = "macos")]
pub const SETTINGS_ORIGIN: f64 = 252.0;
#[derive(Clone, Copy)]
pub struct RailLayout {
    pub width: f64,
    pub header: f64,
    pub row: f64,
}

pub fn rail_layout(s: &State) -> RailLayout {
    if s.db.settings.minimal {
        RailLayout {
            width: if s.db.settings.display == crate::model::Display::Money {
                134.0
            } else {
                104.0
            },
            header: 48.0,
            row: 58.0,
        }
    } else {
        RailLayout {
            width: RAIL_WIDTH,
            header: 48.0,
            row: 52.0,
        }
    }
}

pub const LIP: f64 = 8.0;
pub const CARD_GAP: f64 = 8.0;
pub const CARD_WIDTH: f64 = 310.0;

pub fn card_height(s: &State, idx: usize) -> f64 {
    let show_details = s.db.settings.verbose
        && s.db.models().get(idx).is_some_and(|_| {
            let summary = s.rail_summary(idx);
            !summary.managed || summary.tokens > 0
        });
    if show_details { 184.0 } else { 128.0 }
}

pub fn rail_slots_height(s: &State) -> f64 {
    s.rail_visible().count().max(1) as f64 * rail_layout(s).row
}

pub fn rail_total_height(s: &State) -> f64 {
    2.0 * LIP + rail_layout(s).header + rail_slots_height(s) + 8.0
}

/// Offset of the card from the canvas center. A short rail stays centered
/// when the card needs more vertical space than the rail itself.
fn card_target_y(s: &State, slot: usize, h: f64) -> f64 {
    let top = -rail_total_height(s) * 0.5 + LIP;
    let center = top + rail_layout(s).header + (slot as f64 + 0.5) * rail_layout(s).row;
    let limit = (-top - h * 0.5).max(0.0);
    center.clamp(-limit, limit) - h * 0.5
}

/// Resting tight window size for a given state (always even height).
pub fn resting_size(s: &State) -> (f64, f64) {
    match s.screen {
        Screen::Dot => (19.0, 104.0),
        Screen::Rail => {
            let rh = rail_total_height(s);
            if let Some(idx) = s.open() {
                (
                    rail_layout(s).width + CARD_GAP + CARD_WIDTH,
                    rh.max(card_height(s, idx) + 2.0),
                )
            } else {
                (rail_layout(s).width, rh)
            }
        }
        Screen::Sidebar | Screen::Models | Screen::Costs | Screen::Edit(_) => (360.0, 476.0),
    }
}

fn is_settings(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::Sidebar | Screen::Models | Screen::Costs | Screen::Edit(_)
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum HoverTarget {
    #[default]
    None,
    Gear,
    Close,
    Save,
    Currency,
    AutoCapture,
    Verbose,
    Minimal,
    Update,
    CostRow(usize),
}

pub struct Anim {
    // Main container shell (morphs continuously between Dot, Rail, and Settings)
    pub shell_w: Spring,
    pub shell_top: Spring, // relative to canvas vertical center
    pub shell_h: Spring,
    pub shell_r: Spring,
    pub shell_lip: Spring,

    // Staged mode content opacities
    pub dot_alpha: Spring,
    pub rail_alpha: Spring,
    pub settings_alpha: Spring,

    // Hover / pin detail card in Rail mode
    pub card_open: Spring, // 0..1 horizontal extension
    pub card_h: Spring,
    pub card_slot_y: Spring, // offset from canvas center
    pub card_swap: Spring,   // 0..1 text crossfade while gliding between models
    pub card_curr: Option<usize>,
    pub card_prev: Option<usize>,
    pub card_slide_dir: f64,

    // Settings internal transitions
    pub settings_curr: Screen,
    pub settings_prev: Option<Screen>,
    pub settings_swap: Spring,
    pub settings_slide_dir: f64,
    pub models_tab_t: Spring,
    pub costs_tab_t: Spring,
    pub edit_mode_t: Spring, // 0 = settings tabs, 1 = Edit
    pub seg_pos: [Spring; 3],
    pub detail_t: Spring,
    pub auto_capture_t: Spring,
    pub verbose_t: Spring,
    pub minimal_t: Spring,

    // Costs page transition
    pub page_swap: Spring,
    pub page_dir: f64,
    last_costs_page: usize,

    // Per-slot ring progress, hover & pin emphasis (up to MAX_RAIL = 8 visible models)
    pub ring_frac: [Spring; MAX_RAIL],
    pub slot_hover: [Spring; MAX_RAIL],
    pub pin_active: [Spring; MAX_RAIL],

    // Interactive micro-hovers
    pub gear_hover: Spring,
    pub close_hover: Spring,
    pub save_hover: Spring,
    pub currency_hover: Spring,
    pub capture_hover: Spring,
    pub verbose_hover: Spring,
    pub minimal_hover: Spring,
    pub update_hover: Spring,
    pub row_enabled: [Spring; COSTS_PER_PAGE],
    pub cost_row_hover: [Spring; COSTS_PER_PAGE],
    pub hover_target: HoverTarget,

    // Track screen changes to detect transitions
    last_screen: Screen,
}

impl Default for Anim {
    fn default() -> Self {
        Self::at_dot()
    }
}

impl Anim {
    /// Starts collapsed at the right-edge Dot so initial launch smoothly blooms into the Rail.
    pub fn at_dot() -> Self {
        Self {
            shell_w: Spring::new(19.0, 0.48, 0.95, 0.05),
            shell_top: Spring::new(-38.0, 0.48, 0.95, 0.05),
            shell_h: Spring::new(76.0, 0.48, 0.95, 0.05),
            shell_r: Spring::new(9.0, 0.48, 0.95, 0.05),
            shell_lip: Spring::new(14.0, 0.48, 0.95, 0.05),
            dot_alpha: Spring::new(1.0, 0.30, 1.0, 0.0012),
            rail_alpha: Spring::new(0.0, 0.36, 1.0, 0.0012),
            settings_alpha: Spring::new(0.0, 0.36, 1.0, 0.0012),
            card_open: Spring::new(0.0, 0.40, 0.94, 0.001),
            card_h: Spring::new(128.0, 0.38, 0.92, 0.05),
            card_slot_y: Spring::new(0.0, 0.38, 0.92, 0.05),
            card_swap: Spring::new(1.0, 0.34, 1.0, 0.0012),
            card_curr: None,
            card_prev: None,
            card_slide_dir: 1.0,
            settings_curr: Screen::Sidebar,
            settings_prev: None,
            settings_swap: Spring::new(1.0, 0.34, 1.0, 0.0012),
            settings_slide_dir: 1.0,
            models_tab_t: Spring::new(0.0, 0.34, 1.0, 0.0012),
            costs_tab_t: Spring::new(0.0, 0.34, 1.0, 0.0012),
            edit_mode_t: Spring::new(0.0, 0.34, 1.0, 0.0012),
            seg_pos: [
                Spring::new(0.0, 0.34, 0.92, 0.0012),
                Spring::new(0.0, 0.34, 0.92, 0.0012),
                Spring::new(0.0, 0.34, 0.92, 0.0012),
            ],
            detail_t: Spring::new(0.0, 0.36, 0.94, 0.0012),
            auto_capture_t: Spring::new(0.0, 0.30, 0.92, 0.0015),
            verbose_t: Spring::new(0.0, 0.30, 0.92, 0.0015),
            minimal_t: Spring::new(0.0, 0.30, 0.92, 0.0015),
            page_swap: Spring::new(1.0, 0.32, 1.0, 0.0012),
            page_dir: 1.0,
            last_costs_page: 0,
            ring_frac: [Spring::new(0.0, 0.52, 0.94, 0.001); MAX_RAIL],
            slot_hover: [Spring::new(0.0, 0.26, 1.0, 0.0015); MAX_RAIL],
            pin_active: [Spring::new(0.0, 0.30, 0.94, 0.0015); MAX_RAIL],
            gear_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            close_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            save_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            currency_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            capture_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            verbose_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            minimal_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            update_hover: Spring::new(0.0, 0.24, 1.0, 0.0015),
            row_enabled: [Spring::new(0.0, 0.30, 0.92, 0.0015); COSTS_PER_PAGE],
            cost_row_hover: [Spring::new(0.0, 0.24, 1.0, 0.0015); COSTS_PER_PAGE],
            hover_target: HoverTarget::None,
            last_screen: Screen::Dot,
        }
    }

    pub fn set_hover_target(&mut self, target: HoverTarget) {
        self.hover_target = target;
        self.gear_hover.set_target(
            if target == HoverTarget::Gear {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.close_hover.set_target(
            if target == HoverTarget::Close {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.save_hover.set_target(
            if target == HoverTarget::Save {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.currency_hover.set_target(
            if target == HoverTarget::Currency {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.capture_hover.set_target(
            if target == HoverTarget::AutoCapture {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.verbose_hover.set_target(
            if target == HoverTarget::Verbose {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.minimal_hover.set_target(
            if target == HoverTarget::Minimal {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        self.update_hover.set_target(
            if target == HoverTarget::Update {
                1.0
            } else {
                0.0
            },
            0.24,
            1.0,
        );
        for (i, row) in self.cost_row_hover.iter_mut().enumerate() {
            row.set_target(
                if target == HoverTarget::CostRow(i) {
                    1.0
                } else {
                    0.0
                },
                0.24,
                1.0,
            );
        }
    }

    /// Updates all animation targets from the current application `State`.
    pub fn sync(&mut self, s: &State) {
        let screen = s.screen;
        let prev_screen = self.last_screen;
        self.last_screen = screen;

        // 1. Shell morph targets
        let (tw, ttop, th, tr, tlip) = match screen {
            Screen::Dot => (19.0, -38.0, 76.0, 9.0, 14.0),
            Screen::Rail => {
                let height = rail_total_height(s) - 2.0 * LIP;
                (rail_layout(s).width, -height * 0.5, height, 18.0, LIP)
            }
            Screen::Sidebar | Screen::Models | Screen::Costs | Screen::Edit(_) => {
                (360.0, -230.0, 460.0, 18.0, LIP)
            }
        };

        let expanding = tw > self.shell_w.value + 1.0 || th > self.shell_h.value + 1.0;
        let (shell_resp, shell_damp) = if expanding {
            (0.48, 0.95)
        } else {
            (0.44, 0.96)
        };
        self.shell_w.set_target(tw, shell_resp, shell_damp);
        self.shell_top.set_target(ttop, shell_resp, shell_damp);
        self.shell_h.set_target(th, shell_resp, shell_damp);
        self.shell_r.set_target(tr, shell_resp, shell_damp);
        self.shell_lip.set_target(tlip, shell_resp, shell_damp);

        // 2. Mode content alphas
        let in_dot = screen == Screen::Dot;
        let in_rail = screen == Screen::Rail;
        let in_settings = is_settings(screen);

        self.dot_alpha.set_target(
            if in_dot { 1.0 } else { 0.0 },
            if in_dot { 0.32 } else { 0.15 },
            1.0,
        );
        self.rail_alpha.set_target(
            if in_rail { 1.0 } else { 0.0 },
            if in_rail { 0.36 } else { 0.16 },
            1.0,
        );
        self.settings_alpha.set_target(
            if in_settings { 1.0 } else { 0.0 },
            if in_settings { 0.36 } else { 0.16 },
            1.0,
        );

        // 3. Hover / pin card in Rail mode
        let mut rail_vis = s.rail_visible();
        let desired_card = if in_rail { s.open() } else { None };
        match desired_card {
            Some(idx) => {
                let slot = s.rail_visible().position(|m| m == idx).unwrap_or(0);
                let height = card_height(s, idx);
                let target_y = card_target_y(s, slot, height);
                if self.card_open.value < 0.04 {
                    self.card_h.snap(height);
                    self.card_slot_y.snap(target_y);
                    self.card_curr = Some(idx);
                    self.card_prev = None;
                    self.card_swap.snap(1.0);
                } else if self.card_curr != Some(idx) {
                    self.card_slide_dir = if target_y >= self.card_slot_y.value {
                        1.0
                    } else {
                        -1.0
                    };
                    self.card_prev = self.card_curr;
                    self.card_curr = Some(idx);
                    self.card_swap.snap(0.0);
                    self.card_swap.set_target(1.0, 0.34, 1.0);
                }
                self.card_h.set_target(height, 0.38, 0.92);
                self.card_slot_y.set_target(target_y, 0.38, 0.92);
                self.card_open.set_target(1.0, 0.40, 0.94);
            }
            None => {
                let retract_resp = if in_rail { 0.36 } else { 0.24 };
                self.card_open.set_target(0.0, retract_resp, 0.97);
            }
        }

        // 4. Settings internal screen / tab / segment / toggle transitions
        let prefs = s.db.settings;
        let seg_targets = [
            prefs.display as usize as f64,
            prefs.source as usize as f64,
            prefs.period as usize as f64,
        ];
        if in_settings {
            if !is_settings(prev_screen) && self.settings_alpha.value < 0.08 {
                self.settings_curr = screen;
                self.settings_prev = None;
                self.settings_swap.snap(1.0);
                self.models_tab_t
                    .snap(if screen == Screen::Models { 1.0 } else { 0.0 });
                self.costs_tab_t
                    .snap(if screen == Screen::Costs { 1.0 } else { 0.0 });
                self.edit_mode_t.snap(if matches!(screen, Screen::Edit(_)) {
                    1.0
                } else {
                    0.0
                });
                for (seg, &target) in self.seg_pos.iter_mut().zip(&seg_targets) {
                    seg.snap(target);
                }
                #[cfg(target_os = "macos")]
                self.detail_t.snap(if s.detail { 1.0 } else { 0.0 });
                self.auto_capture_t
                    .snap(if prefs.auto_capture { 1.0 } else { 0.0 });
                self.verbose_t.snap(if prefs.verbose { 1.0 } else { 0.0 });
                self.minimal_t.snap(if prefs.minimal { 1.0 } else { 0.0 });
            } else {
                if self.settings_curr != screen {
                    let rank = |sc: Screen| match sc {
                        Screen::Sidebar => 0,
                        Screen::Models => 1,
                        Screen::Costs => 2,
                        Screen::Edit(_) => 3,
                        _ => 0,
                    };
                    self.settings_slide_dir = if rank(screen) >= rank(self.settings_curr) {
                        1.0
                    } else {
                        -1.0
                    };
                    self.settings_prev = Some(self.settings_curr);
                    self.settings_curr = screen;
                    self.settings_swap.snap(0.0);
                    self.settings_swap.set_target(1.0, 0.34, 1.0);
                }
                if !matches!(screen, Screen::Edit(_)) {
                    self.models_tab_t.set_target(
                        if screen == Screen::Models { 1.0 } else { 0.0 },
                        0.34,
                        1.0,
                    );
                    self.costs_tab_t.set_target(
                        if screen == Screen::Costs { 1.0 } else { 0.0 },
                        0.34,
                        1.0,
                    );
                }
                self.edit_mode_t.set_target(
                    if matches!(screen, Screen::Edit(_)) {
                        1.0
                    } else {
                        0.0
                    },
                    0.34,
                    1.0,
                );
                for (seg, &target) in self.seg_pos.iter_mut().zip(&seg_targets) {
                    seg.set_target(target, 0.34, 0.92);
                }
                #[cfg(target_os = "macos")]
                self.detail_t
                    .set_target(if s.detail { 1.0 } else { 0.0 }, 0.36, 0.94);
                self.auto_capture_t.set_target(
                    if prefs.auto_capture { 1.0 } else { 0.0 },
                    0.30,
                    0.92,
                );
                self.verbose_t
                    .set_target(if prefs.verbose { 1.0 } else { 0.0 }, 0.30, 0.92);
                self.minimal_t
                    .set_target(if prefs.minimal { 1.0 } else { 0.0 }, 0.30, 0.92);
            }
        }

        // Animate a selection in place, but never slide a previous model's
        // switch into the new one when moving between pages.
        if matches!(screen, Screen::Models | Screen::Costs) {
            for (slot, i) in s.visible().enumerate() {
                let value = if s.db.models()[i].hidden { 0.0 } else { 1.0 };
                if prev_screen != screen || self.last_costs_page != s.costs_page {
                    self.row_enabled[slot].snap(value);
                } else {
                    self.row_enabled[slot].set_target(value, 0.30, 0.92);
                }
            }
        }

        // 5. Token costs page transition
        if s.costs_page != self.last_costs_page {
            self.page_dir = if s.costs_page > self.last_costs_page {
                1.0
            } else {
                -1.0
            };
            self.last_costs_page = s.costs_page;
            self.page_swap.snap(0.0);
            self.page_swap.set_target(1.0, 0.32, 1.0);
        }

        // 6. Per-slot ring progress, hover & pin targets (up to MAX_RAIL = 8)
        let models = s.db.models();
        let active_open = if in_rail { s.open() } else { None };
        let snap_hidden_rings = in_dot && self.rail_alpha.value < 0.01;
        for slot in 0..MAX_RAIL {
            if let Some(idx) = rail_vis.next() {
                let frac = models[idx]
                    .summary(s.day, prefs.period)
                    .fraction()
                    .clamp(0.0, 1.0);
                if snap_hidden_rings {
                    self.ring_frac[slot].snap(frac);
                } else {
                    self.ring_frac[slot].set_target(frac, 0.52, 0.94);
                }
                self.slot_hover[slot].set_target(
                    if active_open == Some(idx) { 1.0 } else { 0.0 },
                    0.26,
                    1.0,
                );
                self.pin_active[slot].set_target(
                    if s.pin == Some(idx) { 1.0 } else { 0.0 },
                    0.30,
                    0.94,
                );
            } else {
                if snap_hidden_rings {
                    self.ring_frac[slot].snap(0.0);
                } else {
                    self.ring_frac[slot].set_target(0.0, 0.40, 0.94);
                }
                self.slot_hover[slot].set_target(0.0, 0.24, 1.0);
                self.pin_active[slot].set_target(0.0, 0.24, 1.0);
            }
        }
    }

    /// Advances all springs by `dt` seconds. Returns `true` if another frame is needed.
    pub fn step(&mut self, dt: f64) -> bool {
        let mut active = false;
        active |= self.shell_w.step(dt);
        active |= self.shell_top.step(dt);
        active |= self.shell_h.step(dt);
        active |= self.shell_r.step(dt);
        active |= self.shell_lip.step(dt);
        active |= self.dot_alpha.step(dt);
        active |= self.rail_alpha.step(dt);
        active |= self.settings_alpha.step(dt);
        active |= self.card_open.step(dt);
        active |= self.card_h.step(dt);
        active |= self.card_slot_y.step(dt);
        active |= self.card_swap.step(dt);
        active |= self.settings_swap.step(dt);
        active |= self.models_tab_t.step(dt);
        active |= self.costs_tab_t.step(dt);
        active |= self.edit_mode_t.step(dt);
        for s in &mut self.seg_pos {
            active |= s.step(dt);
        }
        active |= self.detail_t.step(dt);
        active |= self.auto_capture_t.step(dt);
        active |= self.verbose_t.step(dt);
        active |= self.minimal_t.step(dt);
        active |= self.page_swap.step(dt);
        for i in 0..MAX_RAIL {
            active |= self.ring_frac[i].step(dt);
            active |= self.slot_hover[i].step(dt);
            active |= self.pin_active[i].step(dt);
        }
        for row in self.cost_row_hover.iter_mut().chain(&mut self.row_enabled) {
            active |= row.step(dt);
        }
        active |= self.gear_hover.step(dt);
        active |= self.close_hover.step(dt);
        active |= self.save_hover.step(dt);
        active |= self.currency_hover.step(dt);
        active |= self.capture_hover.step(dt);
        active |= self.verbose_hover.step(dt);
        active |= self.minimal_hover.step(dt);
        active |= self.update_hover.step(dt);

        if self.card_open.is_settled() && self.card_open.value <= 0.001 {
            self.card_curr = None;
            self.card_prev = None;
        }
        if self.card_swap.is_settled() {
            self.card_prev = None;
        }
        if self.settings_swap.is_settled() {
            self.settings_prev = None;
        }

        active
    }

    pub fn is_idle(&self) -> bool {
        self.shell_w.is_settled()
            && self.shell_top.is_settled()
            && self.shell_h.is_settled()
            && self.shell_r.is_settled()
            && self.shell_lip.is_settled()
            && self.dot_alpha.is_settled()
            && self.rail_alpha.is_settled()
            && self.settings_alpha.is_settled()
            && self.card_open.is_settled()
            && self.card_h.is_settled()
            && self.card_slot_y.is_settled()
            && self.card_swap.is_settled()
            && self.settings_swap.is_settled()
            && self.models_tab_t.is_settled()
            && self.costs_tab_t.is_settled()
            && self.edit_mode_t.is_settled()
            && self.seg_pos.iter().all(Spring::is_settled)
            && self.detail_t.is_settled()
            && self.auto_capture_t.is_settled()
            && self.verbose_t.is_settled()
            && self.minimal_t.is_settled()
            && self.page_swap.is_settled()
            && self.ring_frac.iter().all(Spring::is_settled)
            && self.slot_hover.iter().all(Spring::is_settled)
            && self.pin_active.iter().all(Spring::is_settled)
            && self.cost_row_hover.iter().all(Spring::is_settled)
            && self.row_enabled.iter().all(Spring::is_settled)
            && self.gear_hover.is_settled()
            && self.close_hover.is_settled()
            && self.save_hover.is_settled()
            && self.currency_hover.is_settled()
            && self.capture_hover.is_settled()
            && self.verbose_hover.is_settled()
            && self.minimal_hover.is_settled()
            && self.update_hover.is_settled()
    }

    /// Effective opacity of the collapsed white dot (only blooms in once pill is near dot size).
    pub fn effective_dot_alpha(&self) -> f64 {
        let geo = smoothstep(38.0, 20.5, self.shell_w.value);
        (self.dot_alpha.value.clamp(0.0, 1.0) * geo).clamp(0.0, 1.0)
    }

    /// Effective opacity of the rail icons/rings (gated so they never crush inside Dot or Settings).
    pub fn effective_rail_alpha(&self, s: &State) -> f64 {
        let width = rail_layout(s).width;
        let above_dot = smoothstep((width * 0.46).min(90.0), width - 4.0, self.shell_w.value);
        let below_settings = smoothstep((width + 85.0).min(310.0), width + 6.0, self.shell_w.value);
        (self.rail_alpha.value.clamp(0.0, 1.0) * above_dot * below_settings).clamp(0.0, 1.0)
    }

    /// Effective opacity of the Settings panel contents (blooms in cleanly as container finishes expanding).
    pub fn effective_settings_alpha(&self) -> f64 {
        let wide = smoothstep(260.0, 352.0, self.shell_w.value);
        let tall = smoothstep(310.0, 452.0, self.shell_h.value);
        (self.settings_alpha.value.clamp(0.0, 1.0) * wide * tall).clamp(0.0, 1.0)
    }

    /// Minimum window canvas `(w, h)` that safely holds both the current animated shapes and target resting size.
    /// Height is always even so vertical screen centering never shifts by 0.5px.
    pub fn required_canvas(&self, s: &State) -> (f64, f64) {
        let (rw, rh) = resting_size(s);
        if self.is_idle() {
            return (rw, rh);
        }
        let max_shell_w = self.shell_w.value.max(self.shell_w.target);
        let max_card_open = self.card_open.value.max(self.card_open.target);
        let max_card_w = if max_card_open > 0.002 {
            rail_layout(s).width + (CARD_GAP + CARD_WIDTH) * max_card_open.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let w = rw.max(max_shell_w).max(max_card_w).ceil();

        let top_curr = (-(self.shell_top.value - self.shell_lip.value)).max(0.0);
        let top_targ = (-(self.shell_top.target - self.shell_lip.target)).max(0.0);
        let bot_curr = self.shell_top.value + self.shell_h.value + self.shell_lip.value;
        let bot_targ = self.shell_top.target + self.shell_h.target + self.shell_lip.target;
        let mut half_h = top_curr.max(top_targ).max(bot_curr).max(bot_targ);
        if max_card_open > 0.002 {
            let y = self.card_slot_y.value;
            half_h = half_h.max(-y).max(y + self.card_h.value);
        }
        let mut h = (half_h * 2.0).ceil().max(rh);
        if (h as i64) % 2 != 0 {
            h += 1.0;
        }
        (w, h)
    }
}
