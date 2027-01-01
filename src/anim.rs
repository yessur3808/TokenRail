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
pub const MINIMAL_WIDTH: f64 = 68.0;
pub const MINIMAL_RADIUS: f64 = 26.0;
pub const MINIMAL_LIP: f64 = 24.0;
pub const MINIMAL_GEAR_GAP: f64 = 12.0;
pub const MINIMAL_GEAR_D: f64 = 42.0;
pub const MINIMAL_GEAR_SPACE: f64 = MINIMAL_GEAR_GAP + MINIMAL_GEAR_D + 6.0;
pub const MINIMAL_CARD_WIDTH: f64 = 264.0;
pub const MINIMAL_CARD_GAP: f64 = 14.0;
pub const MINIMAL_SHADOW_PAD: f64 = 16.0;
pub const SETTINGS_WIDTH: f64 = 396.0;
pub const SETTINGS_HEIGHT: f64 = 524.0;
pub const SETTINGS_CANVAS_H: f64 = SETTINGS_HEIGHT + 2.0 * LIP;
#[cfg(target_os = "macos")]
pub const SETTINGS_ORIGIN: f64 = SETTINGS_HEIGHT * 0.5;

pub fn is_minimal_pill(prefs: crate::model::Settings) -> bool {
    prefs.minimal && !prefs.compact
}

#[derive(Clone, Copy)]
pub struct RailLayout {
    pub width: f64,
    pub header: f64,
    pub row: f64,
    pub footer: f64,
    pub lip: f64,
    pub radius: f64,
}

pub fn rail_layout(s: &State) -> RailLayout {
    if is_minimal_pill(s.db.settings) {
        let count = s.rail_visible().count();
        RailLayout {
            width: MINIMAL_WIDTH,
            header: 12.0,
            row: if count > 4 { 64.0 } else { 78.0 },
            footer: 12.0,
            lip: MINIMAL_LIP,
            radius: MINIMAL_RADIUS,
        }
    } else if s.db.settings.minimal {
        RailLayout {
            width: 60.0,
            header: 48.0,
            row: 58.0,
            footer: 8.0,
            lip: LIP,
            radius: 18.0,
        }
    } else {
        RailLayout {
            width: RAIL_WIDTH,
            header: 48.0,
            row: 52.0,
            footer: 8.0,
            lip: LIP,
            radius: 18.0,
        }
    }
}

pub fn card_width(s: &State) -> f64 {
    if is_minimal_pill(s.db.settings) {
        MINIMAL_CARD_WIDTH
    } else {
        CARD_WIDTH
    }
}

pub fn card_gap(s: &State) -> f64 {
    if is_minimal_pill(s.db.settings) {
        MINIMAL_CARD_GAP
    } else {
        0.0
    }
}

pub fn card_shadow_pad(s: &State) -> f64 {
    if is_minimal_pill(s.db.settings) {
        MINIMAL_SHADOW_PAD
    } else {
        0.0
    }
}

pub fn card_span(s: &State) -> f64 {
    card_width(s) + card_gap(s) + card_shadow_pad(s)
}

// One response for the shell and its contents in each direction. These
// reach 95% of their travel at about 500 ms open and 460 ms closed.
const OPEN_RESPONSE: f64 = 0.72;
const CLOSE_RESPONSE: f64 = 0.66;
const HANDLE_DAMPING: f64 = 0.94;
pub const HANDLE_WIDTH: f64 = 36.0;
pub const HANDLE_HEIGHT: f64 = 48.0;
pub const HANDLE_LIP: f64 = 7.0;
pub const HANDLE_RADIUS: f64 = 17.0;
pub const HANDLE_CANVAS: f64 = HANDLE_HEIGHT + 2.0 * HANDLE_LIP;
pub const LIP: f64 = 8.0;
pub const CARD_WIDTH: f64 = 310.0;

pub fn card_height(s: &State, idx: usize) -> f64 {
    if is_minimal_pill(s.db.settings) {
        let Some(m) = s.db.models().get(idx) else {
            return 116.0;
        };
        let summary = s.rail_summary(idx);
        let has_second_bar =
            summary.account.and_then(|q| q.weekly).is_some() || summary.cache_hit_rate().is_some();
        let has_second_row =
            has_second_bar || summary.managed || summary.budget > 0.0 || summary.calls > 0;
        let base = if has_second_bar {
            142.0
        } else if has_second_row {
            118.0
        } else {
            98.0
        };
        let (freshness, _, prediction) = card_info(s, idx);
        let extra_insight = if !prediction.is_empty() || (!has_second_bar && !freshness.is_empty())
        {
            16.0
        } else {
            0.0
        };
        let verbose_extra = if s.db.settings.verbose && (!summary.managed || summary.tokens > 0) {
            let _ = m;
            46.0
        } else {
            0.0
        };
        return base + extra_insight + verbose_extra;
    }
    let show_details = s.db.settings.verbose
        && s.db.models().get(idx).is_some_and(|_| {
            let summary = s.rail_summary(idx);
            !summary.managed || summary.tokens > 0
        });
    let base = if show_details { 184.0 } else { 128.0 };
    let (freshness, reset, prediction) = card_info(s, idx);
    base + if freshness.is_empty() && reset.is_empty() {
        0.
    } else {
        18.
    } + if prediction.is_empty() { 0. } else { 18. }
}

/// Use the same snapshot for measuring and painting the attached card.
pub fn card_info(s: &State, idx: usize) -> (&str, &str, &str) {
    let Some(m) = s.db.models().get(idx) else {
        return ("", "", "");
    };
    let row = &s.insights["rows"][&m.name];
    let get = |key: &str| row[key].as_str().unwrap_or_default();
    (get("freshness"), get("reset"), get("prediction"))
}

pub fn rail_slots_height(s: &State) -> f64 {
    s.rail_visible().count().max(1) as f64 * rail_layout(s).row
}

/// Height of the main rail pill body (excluding edge-join lips and floating Minimal gear button).
pub fn rail_pill_height(s: &State) -> f64 {
    let layout = rail_layout(s);
    layout.header + rail_slots_height(s) + layout.footer
}

/// Extra vertical room reserved symmetrically around the pill for lips, gear button, and shadows.
pub fn rail_vertical_pad(s: &State) -> f64 {
    if is_minimal_pill(s.db.settings) {
        MINIMAL_GEAR_SPACE
    } else {
        rail_layout(s).lip
    }
}

pub fn rail_total_height(s: &State) -> f64 {
    rail_pill_height(s) + 2.0 * rail_vertical_pad(s)
}

/// Vertical center of slot `slot`'s ring relative to the canvas center.
pub fn slot_ring_y(s: &State, slot: usize) -> f64 {
    let layout = rail_layout(s);
    let top = -rail_pill_height(s) * 0.5;
    let center = top + layout.header + (slot as f64 + 0.5) * layout.row;
    if is_minimal_pill(s.db.settings) {
        center - 9.0
    } else {
        center
    }
}

/// Offset of the card from the canvas center. A short rail stays centered
/// when the card needs more vertical space than the rail itself.
fn card_target_y(s: &State, slot: usize, h: f64) -> f64 {
    let top = -rail_pill_height(s) * 0.5;
    let center = slot_ring_y(s, slot);
    let limit = (-top - h * 0.5).max(0.0);
    center.clamp(-limit, limit) - h * 0.5
}

/// Resting tight window size for a given state (always even height).
pub fn resting_size(s: &State) -> (f64, f64) {
    match s.screen {
        Screen::Dot => (HANDLE_WIDTH, HANDLE_CANVAS),
        Screen::Rail => {
            let rh = rail_total_height(s);
            if let Some(idx) = s.open() {
                let pad = if is_minimal_pill(s.db.settings) {
                    2.0 * MINIMAL_SHADOW_PAD
                } else {
                    2.0
                };
                let mut h = rh.max(card_height(s, idx) + pad).ceil();
                if (h as i64) % 2 != 0 {
                    h += 1.0;
                }
                (rail_layout(s).width + card_span(s), h)
            } else {
                (rail_layout(s).width, rh)
            }
        }
        Screen::Sidebar | Screen::Style | Screen::Models | Screen::Costs | Screen::Edit(_) => {
            (SETTINGS_WIDTH, SETTINGS_CANVAS_H)
        }
    }
}

fn is_settings(screen: Screen) -> bool {
    matches!(
        screen,
        Screen::Sidebar | Screen::Style | Screen::Models | Screen::Costs | Screen::Edit(_)
    )
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum HoverTarget {
    #[default]
    None,
    Gear,
    Refresh,
    Close,
    Back,
    Cancel,
    Save,
    Tab(usize),
    Currency,
    AutoCapture,
    Verbose,
    Update,
    Quit,
    AddModel,
    ResetStyle,
    ColoredIcons,
    Remove,
    CostRow(usize),
    ModelEdit(usize),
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
    pub reduce_motion: bool,
    pub rail_alpha: Spring,
    pub settings_alpha: Spring,

    // Hover / pin detail card in Rail mode
    pub card_open: Spring, // 0..1 horizontal extension
    pub card_h: Spring,
    pub card_slot_y: Spring,  // offset from canvas center
    pub card_arrow_y: Spring, // hovered ring Y offset from canvas center (for Minimal pointer)
    pub card_swap: Spring,    // 0..1 text crossfade while gliding between models
    pub card_curr: Option<usize>,
    pub card_prev: Option<usize>,
    pub card_slide_dir: f64,

    // Settings internal transitions
    pub settings_curr: Screen,
    pub settings_prev: Option<Screen>,
    pub settings_swap: Spring,
    pub settings_slide_dir: f64,
    pub tab_pos: Spring,
    pub edit_mode_t: Spring, // 0 = settings tabs, 1 = Edit
    pub seg_pos: [Spring; 6],
    pub detail_t: Spring,
    pub auto_capture_t: Spring,
    pub verbose_t: Spring,
    pub colored_icons_t: Spring,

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
    pub refresh_hover: Spring,
    pub refresh_turn: Spring,
    pub close_hover: Spring,
    pub back_hover: Spring,
    pub cancel_hover: Spring,
    pub save_hover: Spring,
    pub tab_hover: [Spring; 4],
    pub currency_hover: Spring,
    pub capture_hover: Spring,
    pub verbose_hover: Spring,
    pub update_hover: Spring,
    pub quit_hover: Spring,
    pub add_hover: Spring,
    pub reset_hover: Spring,
    pub icons_hover: Spring,
    pub remove_hover: Spring,
    pub row_enabled: [Spring; COSTS_PER_PAGE],
    pub cost_row_hover: [Spring; COSTS_PER_PAGE],
    pub model_edit_hover: [Spring; COSTS_PER_PAGE],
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
            shell_w: Spring::new(HANDLE_WIDTH, 0.48, 0.95, 0.05),
            shell_top: Spring::new(-HANDLE_HEIGHT / 2.0, 0.48, 0.95, 0.05),
            shell_h: Spring::new(HANDLE_HEIGHT, 0.48, 0.95, 0.05),
            shell_r: Spring::new(HANDLE_RADIUS, 0.48, 0.95, 0.05),
            shell_lip: Spring::new(HANDLE_LIP, 0.48, 0.95, 0.05),
            reduce_motion: false,
            dot_alpha: Spring::new(1.0, 0.30, 1.0, 0.0012),
            rail_alpha: Spring::new(0.0, 0.36, 1.0, 0.0012),
            settings_alpha: Spring::new(0.0, 0.36, 1.0, 0.0012),
            card_open: Spring::new(0.0, 0.40, 0.94, 0.001),
            card_h: Spring::new(128.0, 0.38, 0.92, 0.05),
            card_slot_y: Spring::new(0.0, 0.38, 0.92, 0.05),
            card_arrow_y: Spring::new(0.0, 0.36, 0.92, 0.05),
            card_swap: Spring::new(1.0, 0.34, 1.0, 0.0012),
            card_curr: None,
            card_prev: None,
            card_slide_dir: 1.0,
            settings_curr: Screen::Sidebar,
            settings_prev: None,
            settings_swap: Spring::new(1.0, 0.28, 1.0, 0.0012),
            settings_slide_dir: 1.0,
            tab_pos: Spring::new(0.0, 0.30, 0.94, 0.0012),
            edit_mode_t: Spring::new(0.0, 0.28, 1.0, 0.0012),
            seg_pos: [Spring::new(0.0, 0.30, 0.94, 0.0012); 6],
            detail_t: Spring::new(0.0, 0.30, 0.94, 0.0012),
            auto_capture_t: Spring::new(0.0, 0.26, 0.94, 0.0015),
            verbose_t: Spring::new(0.0, 0.26, 0.94, 0.0015),
            colored_icons_t: Spring::new(0.0, 0.26, 1.0, 0.0015),
            page_swap: Spring::new(1.0, 0.28, 1.0, 0.0012),
            page_dir: 1.0,
            last_costs_page: 0,
            ring_frac: [Spring::new(0.0, 0.52, 0.94, 0.001); MAX_RAIL],
            slot_hover: [Spring::new(0.0, 0.26, 1.0, 0.0015); MAX_RAIL],
            pin_active: [Spring::new(0.0, 0.30, 0.94, 0.0015); MAX_RAIL],
            refresh_hover: Spring::new(0.0, 0.22, 1.0, 0.0015),
            refresh_turn: Spring::new(0.0, 0.54, 1.0, 0.001),
            gear_hover: Spring::new(0.0, 0.22, 1.0, 0.0015),
            close_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            back_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            cancel_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            save_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            tab_hover: [Spring::new(0.0, 0.20, 1.0, 0.0015); 4],
            currency_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            capture_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            verbose_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            update_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            quit_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            add_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            reset_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            icons_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            remove_hover: Spring::new(0.0, 0.20, 1.0, 0.0015),
            row_enabled: [Spring::new(0.0, 0.26, 0.94, 0.0015); COSTS_PER_PAGE],
            cost_row_hover: [Spring::new(0.0, 0.20, 1.0, 0.0015); COSTS_PER_PAGE],
            model_edit_hover: [Spring::new(0.0, 0.20, 1.0, 0.0015); COSTS_PER_PAGE],
            hover_target: HoverTarget::None,
            last_screen: Screen::Dot,
        }
    }

    pub fn set_hover_target(&mut self, target: HoverTarget) {
        self.hover_target = target;
        let hit = |active: bool| if active { 1.0 } else { 0.0 };
        self.refresh_hover
            .set_target(hit(target == HoverTarget::Refresh), 0.22, 1.0);
        self.gear_hover
            .set_target(hit(target == HoverTarget::Gear), 0.22, 1.0);
        self.close_hover
            .set_target(hit(target == HoverTarget::Close), 0.20, 1.0);
        self.back_hover
            .set_target(hit(target == HoverTarget::Back), 0.20, 1.0);
        self.cancel_hover
            .set_target(hit(target == HoverTarget::Cancel), 0.20, 1.0);
        self.save_hover
            .set_target(hit(target == HoverTarget::Save), 0.20, 1.0);
        for (i, tab) in self.tab_hover.iter_mut().enumerate() {
            tab.set_target(hit(target == HoverTarget::Tab(i)), 0.20, 1.0);
        }
        self.currency_hover
            .set_target(hit(target == HoverTarget::Currency), 0.20, 1.0);
        self.capture_hover
            .set_target(hit(target == HoverTarget::AutoCapture), 0.20, 1.0);
        self.verbose_hover
            .set_target(hit(target == HoverTarget::Verbose), 0.20, 1.0);
        self.update_hover
            .set_target(hit(target == HoverTarget::Update), 0.20, 1.0);
        self.quit_hover
            .set_target(hit(target == HoverTarget::Quit), 0.20, 1.0);
        self.add_hover
            .set_target(hit(target == HoverTarget::AddModel), 0.20, 1.0);
        self.icons_hover
            .set_target(hit(target == HoverTarget::ColoredIcons), 0.20, 1.0);
        self.reset_hover
            .set_target(hit(target == HoverTarget::ResetStyle), 0.20, 1.0);
        self.remove_hover
            .set_target(hit(target == HoverTarget::Remove), 0.20, 1.0);
        for i in 0..COSTS_PER_PAGE {
            self.cost_row_hover[i].set_target(
                hit(target == HoverTarget::CostRow(i) || target == HoverTarget::ModelEdit(i)),
                0.20,
                1.0,
            );
            self.model_edit_hover[i].set_target(
                hit(target == HoverTarget::ModelEdit(i)),
                0.20,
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
            Screen::Dot => (
                HANDLE_WIDTH,
                -HANDLE_HEIGHT / 2.0,
                HANDLE_HEIGHT,
                HANDLE_RADIUS,
                HANDLE_LIP,
            ),
            Screen::Rail => {
                let layout = rail_layout(s);
                let height = rail_pill_height(s);
                (
                    layout.width,
                    -height * 0.5,
                    height,
                    layout.radius,
                    layout.lip,
                )
            }
            Screen::Sidebar | Screen::Style | Screen::Models | Screen::Costs | Screen::Edit(_) => (
                SETTINGS_WIDTH,
                -SETTINGS_HEIGHT * 0.5,
                SETTINGS_HEIGHT,
                20.0,
                LIP,
            ),
        };

        let expanding = tw > self.shell_w.value + 1.0 || th > self.shell_h.value + 1.0;
        // Reload and hover events can sync repeatedly during a transition.
        // Keep the current response until the handle has finished unfolding.
        let opening =
            screen == Screen::Rail && (prev_screen == Screen::Dot || self.dot_alpha.value > 0.);
        let (shell_resp, shell_damp) = if screen == Screen::Dot {
            (CLOSE_RESPONSE, HANDLE_DAMPING)
        } else if opening {
            (OPEN_RESPONSE, HANDLE_DAMPING)
        } else if expanding {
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

        self.dot_alpha
            .set_target(if in_dot { 1.0 } else { 0.0 }, shell_resp, shell_damp);
        self.rail_alpha.set_target(
            if in_rail { 1.0 } else { 0.0 },
            if in_dot {
                CLOSE_RESPONSE
            } else if in_rail {
                0.36
            } else {
                0.16
            },
            if in_dot { HANDLE_DAMPING } else { 1.0 },
        );
        self.settings_alpha.set_target(
            if in_settings { 1.0 } else { 0.0 },
            if in_settings { 0.36 } else { 0.16 },
            1.0,
        );

        if self.reduce_motion {
            for spring in [
                &mut self.shell_w,
                &mut self.shell_h,
                &mut self.shell_top,
                &mut self.shell_lip,
                &mut self.shell_r,
                &mut self.dot_alpha,
                &mut self.rail_alpha,
                &mut self.settings_alpha,
            ] {
                spring.snap(spring.target);
            }
        }
        // 3. Hover / pin card in Rail mode
        let mut rail_vis = s.rail_visible();
        let desired_card = if in_rail { s.open() } else { None };
        match desired_card {
            Some(idx) => {
                let slot = s.rail_visible().position(|m| m == idx).unwrap_or(0);
                let height = card_height(s, idx);
                let target_y = card_target_y(s, slot, height);
                let arrow_y = slot_ring_y(s, slot);
                if self.card_open.value < 0.04 {
                    self.card_h.snap(height);
                    self.card_slot_y.snap(target_y);
                    self.card_arrow_y.snap(arrow_y);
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
                self.card_arrow_y.set_target(arrow_y, 0.36, 0.92);
                self.card_open.set_target(1.0, 0.40, 0.94);
            }
            None => {
                let retract_resp = if in_rail { 0.36 } else { 0.24 };
                self.card_open.set_target(0.0, retract_resp, 0.97);
            }
        }

        // 4. Settings internal screen / tab / segment / toggle transitions
        let prefs = s.db.settings;
        let style = prefs.appearance;
        let seg_targets = [
            prefs.display as usize as f64,
            prefs.source as usize as f64,
            prefs.period as usize as f64,
            if style.glass { 0.0 } else { 1.0 },
            match style.tint {
                crate::model::Tint::System => 0.0,
                crate::model::Tint::Light => 1.0,
                crate::model::Tint::Dark => 2.0,
            },
            if !prefs.minimal {
                0.0
            } else if prefs.compact {
                2.0
            } else {
                1.0
            },
        ];
        let tab_index = |sc: Screen| match sc {
            Screen::Sidebar => Some(0.0),
            Screen::Models => Some(1.0),
            Screen::Costs => Some(2.0),
            Screen::Style => Some(3.0),
            _ => None,
        };
        if in_settings {
            let entering = !is_settings(prev_screen) && self.settings_alpha.value < 0.08;
            let icons = if style.colored_icons { 1.0 } else { 0.0 };
            if entering || self.reduce_motion {
                self.colored_icons_t.snap(icons);
            } else {
                self.colored_icons_t.set_target(icons, 0.26, 1.0);
            }
            if entering {
                self.settings_curr = screen;
                self.settings_prev = None;
                self.settings_swap.snap(1.0);
                if let Some(pos) = tab_index(screen) {
                    self.tab_pos.snap(pos);
                }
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
            } else {
                if self.settings_curr != screen {
                    let rank = |sc: Screen| match sc {
                        Screen::Sidebar => 0,
                        Screen::Models => 1,
                        Screen::Costs => 2,
                        Screen::Style => 3,
                        Screen::Edit(_) => 4,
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
                    self.settings_swap.set_target(1.0, 0.28, 1.0);
                }
                if let Some(pos) = tab_index(screen) {
                    self.tab_pos.set_target(pos, 0.30, 0.94);
                }
                self.edit_mode_t.set_target(
                    if matches!(screen, Screen::Edit(_)) {
                        1.0
                    } else {
                        0.0
                    },
                    0.28,
                    1.0,
                );
                for (seg, &target) in self.seg_pos.iter_mut().zip(&seg_targets) {
                    seg.set_target(target, 0.30, 0.94);
                }
                #[cfg(target_os = "macos")]
                self.detail_t
                    .set_target(if s.detail { 1.0 } else { 0.0 }, 0.30, 0.94);
                self.auto_capture_t.set_target(
                    if prefs.auto_capture { 1.0 } else { 0.0 },
                    0.26,
                    0.94,
                );
                self.verbose_t
                    .set_target(if prefs.verbose { 1.0 } else { 0.0 }, 0.26, 0.94);
            }
        }

        // Animate a selection in place, but never slide a previous model's
        // switch into the new one when moving between pages.
        if matches!(screen, Screen::Models | Screen::Costs) {
            for (slot, i) in s.visible().enumerate() {
                let value = if s.listed(i).0.hidden() { 0.0 } else { 1.0 };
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
        let active_open = if in_rail { s.open() } else { None };
        let snap_hidden_rings = in_dot && self.rail_alpha.value < 0.01;
        for slot in 0..MAX_RAIL {
            if let Some(idx) = rail_vis.next() {
                let frac = s.rail_summary(idx).fraction().clamp(0.0, 1.0);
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
        active |= self.card_arrow_y.step(dt);
        active |= self.card_swap.step(dt);
        active |= self.settings_swap.step(dt);
        active |= self.tab_pos.step(dt);
        active |= self.edit_mode_t.step(dt);
        for s in &mut self.seg_pos {
            active |= s.step(dt);
        }
        active |= self.detail_t.step(dt);
        active |= self.auto_capture_t.step(dt);
        active |= self.verbose_t.step(dt);
        active |= self.colored_icons_t.step(dt);
        active |= self.page_swap.step(dt);
        for i in 0..MAX_RAIL {
            active |= self.ring_frac[i].step(dt);
            active |= self.slot_hover[i].step(dt);
            active |= self.pin_active[i].step(dt);
        }
        for row in self
            .cost_row_hover
            .iter_mut()
            .chain(&mut self.row_enabled)
            .chain(&mut self.model_edit_hover)
        {
            active |= row.step(dt);
        }
        for tab in &mut self.tab_hover {
            active |= tab.step(dt);
        }
        active |= self.refresh_hover.step(dt);
        active |= self.refresh_turn.step(dt);
        active |= self.gear_hover.step(dt);
        active |= self.close_hover.step(dt);
        active |= self.back_hover.step(dt);
        active |= self.cancel_hover.step(dt);
        active |= self.save_hover.step(dt);
        active |= self.currency_hover.step(dt);
        active |= self.capture_hover.step(dt);
        active |= self.verbose_hover.step(dt);
        active |= self.update_hover.step(dt);
        active |= self.quit_hover.step(dt);
        active |= self.add_hover.step(dt);
        active |= self.reset_hover.step(dt);
        active |= self.icons_hover.step(dt);
        active |= self.remove_hover.step(dt);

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
            && self.card_arrow_y.is_settled()
            && self.card_swap.is_settled()
            && self.settings_swap.is_settled()
            && self.tab_pos.is_settled()
            && self.edit_mode_t.is_settled()
            && self.seg_pos.iter().all(Spring::is_settled)
            && self.detail_t.is_settled()
            && self.auto_capture_t.is_settled()
            && self.verbose_t.is_settled()
            && self.colored_icons_t.is_settled()
            && self.page_swap.is_settled()
            && self.ring_frac.iter().all(Spring::is_settled)
            && self.slot_hover.iter().all(Spring::is_settled)
            && self.pin_active.iter().all(Spring::is_settled)
            && self.cost_row_hover.iter().all(Spring::is_settled)
            && self.row_enabled.iter().all(Spring::is_settled)
            && self.model_edit_hover.iter().all(Spring::is_settled)
            && self.tab_hover.iter().all(Spring::is_settled)
            && self.refresh_hover.is_settled()
            && self.refresh_turn.is_settled()
            && self.gear_hover.is_settled()
            && self.close_hover.is_settled()
            && self.back_hover.is_settled()
            && self.cancel_hover.is_settled()
            && self.save_hover.is_settled()
            && self.currency_hover.is_settled()
            && self.capture_hover.is_settled()
            && self.verbose_hover.is_settled()
            && self.update_hover.is_settled()
            && self.quit_hover.is_settled()
            && self.add_hover.is_settled()
            && self.reset_hover.is_settled()
            && self.icons_hover.is_settled()
            && self.remove_hover.is_settled()
    }

    /// Effective opacity of the collapsed orb (only blooms in once pill is near dot size).
    pub fn effective_dot_alpha(&self) -> f64 {
        let geo = smoothstep(64.0, HANDLE_WIDTH + 1.0, self.shell_w.value);
        (self.dot_alpha.value.clamp(0.0, 1.0) * geo).clamp(0.0, 1.0)
    }

    /// A common, interruptible path from the orb to each model ring. The
    /// center rows lead slightly so the outer ones follow the growing shell.
    pub fn unfold(&self, slot: usize, count: usize) -> f64 {
        let distance = (slot as f64 + 0.5 - count as f64 * 0.5).abs();
        let lag = 0.028 * distance;
        ((1.0 - self.dot_alpha.value - lag) / (1.0 - lag)).clamp(0.0, 1.0)
    }

    // Follow the shell so that even the outer rings of an eight-row rail
    // remain inside its edges during fast reversals.
    pub fn travel(&self, progress: f64, pill_height: f64) -> f64 {
        let denom = (pill_height - HANDLE_HEIGHT).max(1.0);
        let room = (self.shell_h.value - HANDLE_HEIGHT) / denom;
        // The spring already eases in and out. Easing again would cause
        // a burst of speed followed by an abrupt stop at the shell edge.
        progress.min(room.max(0.))
    }

    #[cfg(target_os = "macos")]
    pub fn ring_offset(&self, s: &State, travel: f64) -> f64 {
        let start = HANDLE_WIDTH * 0.5;
        let layout = rail_layout(s);
        let end = if is_minimal_pill(s.db.settings) {
            layout.width * 0.5
        } else {
            layout.width - if s.db.settings.minimal { 30. } else { 32. }
        };
        start + (end - start) * travel
    }

    /// Effective opacity of the rail icons/rings (gated so they never crush inside Dot or Settings).
    pub fn effective_rail_alpha(&self, s: &State) -> f64 {
        let width = rail_layout(s).width;
        let above_dot = smoothstep(HANDLE_WIDTH, width * 0.70, self.shell_w.value);
        let below_settings = smoothstep((width + 85.0).min(310.0), width + 6.0, self.shell_w.value);
        (self.rail_alpha.value.clamp(0.0, 1.0) * above_dot * below_settings).clamp(0.0, 1.0)
    }

    /// Effective opacity of the Settings panel contents (blooms in cleanly as container finishes expanding).
    pub fn effective_settings_alpha(&self) -> f64 {
        let wide = smoothstep(260.0, SETTINGS_WIDTH - 8.0, self.shell_w.value);
        let tall = smoothstep(310.0, SETTINGS_HEIGHT - 8.0, self.shell_h.value);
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
            rail_layout(s).width + card_span(s) * max_card_open.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let w = rw.max(max_shell_w).max(max_card_w).ceil();

        let pad_extra = if is_minimal_pill(s.db.settings) {
            MINIMAL_GEAR_SPACE
        } else {
            0.0
        };
        let top_curr = (-(self.shell_top.value - self.shell_lip.value)).max(0.0);
        let top_targ = (-(self.shell_top.target - self.shell_lip.target)).max(0.0);
        let bot_curr =
            self.shell_top.value + self.shell_h.value + self.shell_lip.value.max(pad_extra);
        let bot_targ =
            self.shell_top.target + self.shell_h.target + self.shell_lip.target.max(pad_extra);
        let mut half_h = top_curr.max(top_targ).max(bot_curr).max(bot_targ);
        if max_card_open > 0.002 {
            let shadow = card_shadow_pad(s);
            let y = self.card_slot_y.value;
            half_h = half_h
                .max(-(y - shadow))
                .max(y + self.card_h.value + shadow);
        }
        let mut h = (half_h * 2.0).ceil().max(rh);
        if (h as i64) % 2 != 0 {
            h += 1.0;
        }
        (w, h)
    }
}
