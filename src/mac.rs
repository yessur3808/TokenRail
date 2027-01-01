use objc2::AnyThread;
mod desktop;
mod draw;
mod feedback;
mod glass;
mod orb;
mod swipe;
use crate::{
    anim::{self, Anim, HoverTarget},
    capture,
    model::*,
    state::*,
    storage::{self, directory, today},
    update::{self, ReleaseInfo, UpdateState, Version},
};
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    sel,
};
use objc2_app_kit::*;
use objc2_foundation::*;
use std::{
    cell::{Cell, RefCell},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}
fn channel() -> &'static NSString {
    ns_string!("org.curie.TokenRail.usageDidChange")
}
fn update_channel() -> &'static NSString {
    ns_string!("org.curie.TokenRail.updateDidChange")
}
pub fn notify() {
    autoreleasepool(|_| unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(channel(), None, None, true)
    });
}
// The per-user job owns its interpreter, capture options and provider paths.
// Never execute a script or read credentials from the app's data directory.
pub(super) fn request_companion_refresh() {
    if std::env::var_os("TOKENRAIL_HOME").is_some() {
        return;
    }
    let dir = directory();
    if !dir.join("account-usage.json").is_file() {
        return;
    }
    let marker = dir.join("refresh-request");
    if let Err(e) = std::fs::File::create_new(marker)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return;
    }
    // Don't interrupt an active import. A busy job can pick the request
    // up on its next scheduled pass.
    let uid = unsafe { libc::getuid() };
    let _ = std::process::Command::new("/bin/launchctl")
        .args(["kickstart", &format!("gui/{uid}/local.tokenrail.sync")])
        .output();
}

fn notify_update() {
    autoreleasepool(|_| unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(
                update_channel(),
                None,
                None,
                true,
            )
    });
}

mod fsevents {
    use super::*;
    use std::ffi::{c_char, c_void};

    const K_FS_EVENT_STREAM_EVENT_ID_SINCE_NOW: u64 = 0xFFFF_FFFF_FFFF_FFFF;
    const K_FS_EVENT_STREAM_CREATE_FLAG_IGNORE_SELF: u32 = 0x0000_0008;

    #[repr(C)]
    struct FSEventStreamContext {
        version: isize,
        info: *mut c_void,
        retain: Option<extern "C" fn(*const c_void) -> *const c_void>,
        release: Option<extern "C" fn(*const c_void)>,
        copy_description: Option<extern "C" fn(*const c_void) -> *const c_void>,
    }

    type FSEventStreamCallback = extern "C" fn(
        stream_ref: *const c_void,
        client_info: *mut c_void,
        num_events: usize,
        event_paths: *mut c_void,
        event_flags: *const u32,
        event_ids: *const u64,
    );

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn FSEventStreamCreate(
            allocator: *const c_void,
            callback: FSEventStreamCallback,
            context: *mut FSEventStreamContext,
            paths_to_watch: *const c_void,
            since_when: u64,
            latency: f64,
            flags: u32,
        ) -> *mut c_void;
        fn FSEventStreamSetDispatchQueue(stream_ref: *mut c_void, q: *mut c_void);
        fn FSEventStreamStart(stream_ref: *mut c_void) -> u8;
        fn FSEventStreamStop(stream_ref: *mut c_void);
        fn FSEventStreamInvalidate(stream_ref: *mut c_void);
        fn FSEventStreamRelease(stream_ref: *mut c_void);
    }

    unsafe extern "C" {
        fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> *mut c_void;
        fn dispatch_release(object: *mut c_void);
    }

    extern "C" fn on_fs_events(
        _stream: *const c_void,
        _info: *mut c_void,
        _num_events: usize,
        _paths: *mut c_void,
        _flags: *const u32,
        _ids: *const u64,
    ) {
        // Invoked by macOS fseventsd on our background serial GCD queue with 1.5s coalescing.
        if let Ok(report) = capture::sync_default(&directory())
            && (report.events > 0 || report.models_discovered > 0)
        {
            notify();
        }
    }

    pub struct AgentWatcher {
        stream: *mut c_void,
        queue: *mut c_void,
        watched: Vec<std::path::PathBuf>,
    }

    impl AgentWatcher {
        pub fn watched(&self) -> &[std::path::PathBuf] {
            &self.watched
        }

        pub fn start(dirs: Vec<std::path::PathBuf>) -> Option<Self> {
            let strings: Vec<Retained<NSString>> = dirs
                .iter()
                .filter_map(|p| p.to_str())
                .map(NSString::from_str)
                .collect();
            if strings.is_empty() {
                return None;
            }
            let paths = NSArray::from_retained_slice(&strings);
            let mut ctx = FSEventStreamContext {
                version: 0,
                info: std::ptr::null_mut(),
                retain: None,
                release: None,
                copy_description: None,
            };
            let label = c"org.curie.TokenRail.fsevents";
            unsafe {
                let queue = dispatch_queue_create(label.as_ptr(), std::ptr::null());
                if queue.is_null() {
                    return None;
                }
                let stream = FSEventStreamCreate(
                    std::ptr::null(),
                    on_fs_events,
                    &mut ctx,
                    Retained::as_ptr(&paths).cast::<c_void>(),
                    K_FS_EVENT_STREAM_EVENT_ID_SINCE_NOW,
                    1.5,
                    K_FS_EVENT_STREAM_CREATE_FLAG_IGNORE_SELF,
                );
                if stream.is_null() {
                    dispatch_release(queue);
                    return None;
                }
                FSEventStreamSetDispatchQueue(stream, queue);
                if FSEventStreamStart(stream) == 0 {
                    FSEventStreamInvalidate(stream);
                    FSEventStreamRelease(stream);
                    dispatch_release(queue);
                    return None;
                }
                Some(Self {
                    stream,
                    queue,
                    watched: dirs,
                })
            }
        }
    }

    impl Drop for AgentWatcher {
        fn drop(&mut self) {
            unsafe {
                FSEventStreamStop(self.stream);
                FSEventStreamInvalidate(self.stream);
                FSEventStreamRelease(self.stream);
                dispatch_release(self.queue);
            }
        }
    }
}

const SETTINGS_PAD: f64 = 16.0;
const SETTINGS_CONTENT_W: f64 = anim::SETTINGS_WIDTH - 2.0 * SETTINGS_PAD; // 364.0
const HEADER_Y: f64 = 26.0;
const TAB_BAR_Y: f64 = 46.0;
const TAB_BAR_H: f64 = 36.0;
const FOOTER_DIVIDER_Y: f64 = 464.0;
const FOOTER_BTN_Y: f64 = 474.0;
const FOOTER_BTN_H: f64 = 36.0;
const CANCEL_BTN_W: f64 = 104.0;
const SAVE_BTN_X: f64 = 128.0;
const SAVE_BTN_W: f64 = 252.0;

const MODEL_ROW_HEIGHT: f64 = 54.0;
fn model_row_y(slot: usize) -> f64 {
    130.0 + (slot as f64 + 0.5) * MODEL_ROW_HEIGHT
}

const COST_ROW_HEIGHT: f64 = 34.0;
fn cost_row_y(slot: usize) -> f64 {
    158.0 + (slot as f64 + 0.5) * COST_ROW_HEIGHT
}

const PREF_CARD_Y: f64 = 228.0;
const PREF_ROW_H: f64 = 47.5;
fn pref_row_rect(row: usize) -> NSRect {
    rect(
        SETTINGS_PAD,
        PREF_CARD_Y + row as f64 * PREF_ROW_H,
        SETTINGS_CONTENT_W,
        PREF_ROW_H,
    )
}

const UPDATE_PILL_RECT: NSRect = NSRect::new(NSPoint::new(16.0, 426.0), NSSize::new(270.0, 30.0));
const QUIT_BTN_RECT: NSRect = NSRect::new(NSPoint::new(294.0, 426.0), NSSize::new(86.0, 30.0));
const ADD_BTN_MODELS: NSRect = NSRect::new(NSPoint::new(308.0, 96.0), NSSize::new(72.0, 26.0));
const ADD_BTN_COSTS: NSRect = NSRect::new(NSPoint::new(284.0, 95.0), NSSize::new(96.0, 28.0));
const ICON_STYLE_RECT: NSRect = NSRect::new(
    NSPoint::new(SETTINGS_PAD, 182.0),
    NSSize::new(SETTINGS_CONTENT_W, 42.0),
);
const RESET_STYLE_RECT: NSRect = NSRect::new(NSPoint::new(122.0, 426.0), NSSize::new(152.0, 30.0));
const BACK_BTN_RECT: NSRect = NSRect::new(NSPoint::new(16.0, 13.0), NSSize::new(68.0, 26.0));

struct EditLayout {
    card1: NSRect,
    card2: NSRect,
    card3: Option<NSRect>,
    fields: Vec<NSRect>,
    remove_rect: Option<NSRect>,
    hint_y: f64,
}

/// Shared geometry for the Edit screen so drawn input wells and native `NSTextField`
/// subviews never drift apart across Live/Manual or New/Existing combinations.
fn edit_layout(has_name: bool, manual: bool) -> EditLayout {
    let mut fields = Vec::with_capacity(10);
    let c1_y = 84.0;
    let lim_y = if has_name {
        fields.push(rect(30.0, 105.0, 336.0, 24.0));
        147.0
    } else {
        97.0
    };
    fields.push(rect(30.0, lim_y + 9.0, 162.0, 24.0));
    fields.push(rect(204.0, lim_y + 9.0, 162.0, 24.0));
    let c1_bot = lim_y + 43.0;
    let card1 = rect(SETTINGS_PAD, c1_y, SETTINGS_CONTENT_W, c1_bot - c1_y);

    let c2_y = c1_bot + 8.0;
    fields.push(rect(30.0, c2_y + 38.0, 162.0, 24.0));
    fields.push(rect(204.0, c2_y + 38.0, 162.0, 24.0));
    fields.push(rect(30.0, c2_y + 82.0, 162.0, 24.0));
    fields.push(rect(204.0, c2_y + 82.0, 162.0, 24.0));
    let c2_bot = c2_y + 116.0;
    let card2 = rect(SETTINGS_PAD, c2_y, SETTINGS_CONTENT_W, c2_bot - c2_y);

    let (card3, last_bot) = if manual {
        let c3_y = c2_bot + 8.0;
        fields.push(rect(30.0, c3_y + 38.0, 106.0, 24.0));
        fields.push(rect(145.0, c3_y + 38.0, 106.0, 24.0));
        fields.push(rect(260.0, c3_y + 38.0, 106.0, 24.0));
        let c3_bot = c3_y + 72.0;
        (
            Some(rect(SETTINGS_PAD, c3_y, SETTINGS_CONTENT_W, c3_bot - c3_y)),
            c3_bot,
        )
    } else {
        (None, c2_bot)
    };

    let remove_rect =
        (!has_name).then(|| rect(SETTINGS_PAD, last_bot + 12.0, SETTINGS_CONTENT_W, 32.0));
    let hint_y = if remove_rect.is_some() {
        (last_bot + 58.0).min(444.0)
    } else {
        (last_bot + 20.0).min(444.0)
    };

    EditLayout {
        card1,
        card2,
        card3,
        fields,
        remove_rect,
        hint_y,
    }
}

fn contains(r: NSRect, x: f64, y: f64) -> bool {
    x >= r.origin.x
        && x <= r.origin.x + r.size.width
        && y >= r.origin.y
        && y <= r.origin.y + r.size.height
}

#[derive(Clone, Copy)]
enum Slider {
    Transparency,
    Blur,
}

impl Slider {
    const INSET: f64 = 30.;
    const LENGTH: f64 = anim::SETTINGS_WIDTH - 2. * Self::INSET;

    fn limit(self) -> u8 {
        match self {
            Self::Transparency => 80,
            Self::Blur => 100,
        }
    }
    fn value_at(self, x: f64, right: f64) -> u8 {
        let left = right - Self::INSET - Self::LENGTH;
        (((x - left) / Self::LENGTH).clamp(0., 1.) * f64::from(self.limit())).round() as u8
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum SettingsPanel {
    #[default]
    Rail,
    Desktop,
    Insights,
}

#[derive(Clone, Copy)]
enum Action {
    Style,
    Slide(Slider),
    ResetStyle,
    ColoredIcons,
    Refresh,
    Pin(usize),
    Page(isize),
    Sidebar,
    Models,
    CursorFilter(bool),
    Costs,
    Edit(Option<usize>),
    Cancel,
    Save,
    Currency,
    AutoCapture,
    Verbose,
    Panel(SettingsPanel),
    Alerts,
    GroupLimits,
    SmartOrb,
    Focus,
    Shortcut,
    NextDisplay,
    SpendChart(bool),
    ChartDay(usize),
    ToggleModel(usize),
    Update,
    SetDetail(bool),
    Select(usize, usize),
    Quit,
    Remove,
}

#[derive(Default)]
struct Data {
    desktop: desktop::Desktop,
    swipe: RefCell<swipe::Swipe>,
    drag: Cell<Option<Slider>>,
    state: RefCell<State>,
    anim: RefCell<Anim>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    last_tick: Cell<Option<Instant>>,
    fields: RefCell<Vec<Retained<NSTextField>>>,
    icons: RefCell<draw::Icons>,
    orb: std::cell::OnceCell<orb::Orb>,
    glass: std::cell::OnceCell<glass::Glass>,
    hits: RefCell<Vec<(NSRect, Action)>>,
    update: Arc<Mutex<UpdateState>>,
    last_capture: Cell<Option<Instant>>,
    last_click_refresh: Cell<Option<Instant>>,
    last_write: Cell<[Option<std::time::SystemTime>; 4]>,
    capture_running: Arc<AtomicBool>,
    watcher: RefCell<Option<fsevents::AgentWatcher>>,
}

// Borderless panels normally refuse keyboard focus. Only request it for the editor.
define_class!(
    #[unsafe(super = NSPanel)]
    #[thread_kind = MainThreadOnly]
    struct Panel;
    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn key(&self) -> bool {
            true
        }
    }
);

define_class!(
    #[unsafe(super = NSView)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Data]
    struct Rail;
    impl Rail {
        #[unsafe(method(isFlipped))]
        fn flipped(&self) -> bool {
            true
        }
        #[unsafe(method(acceptsFirstMouse:))]
        fn first(&self, _event: Option<&NSEvent>) -> bool {
            true
        }
        #[unsafe(method(viewDidChangeEffectiveAppearance))]
        fn appearance_changed(&self) {
            unsafe { let _: () = msg_send![super(self), viewDidChangeEffectiveAppearance]; }
            if let Some(orb) = self.ivars().orb.get() {
                orb.set_appearance(&self.effectiveAppearance());
            }
            self.setNeedsDisplay(true);
        }
        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) {
            NSColor::clearColor().setFill();
            NSRectFillUsingOperation(dirty, NSCompositingOperation::Copy);
            let data = self.ivars();
            let size = self.canvas();
            let update = data
                .update
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            draw::Canvas {
                swipe: &data.swipe.borrow(),
                icons: &mut data.icons.borrow_mut(),
                hits: &mut data.hits.borrow_mut(),
                canvas_w: size.width,
                canvas_h: size.height,
                opacity: if data.glass.get().is_some_and(|g|g.reduced.get()) {1.0} else {
                    data.state.borrow().db.settings.appearance.opacity()
                },
            }
            .paint(&data.state.borrow(), &data.anim.borrow(), &update);
        }
        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self,event:&NSEvent) {
            self.settings_gesture(event,false);
        }
        #[unsafe(method(swipeWithEvent:))]
        fn swipe(&self,event:&NSEvent) {
            self.settings_gesture(event,true);
        }
        #[unsafe(method(mouseEntered:))]
        fn enter(&self, event: &NSEvent) {
            self.pointer(event);
        }
        #[unsafe(method(mouseMoved:))]
        fn moved(&self, event: &NSEvent) {
            self.pointer(event);
        }
        #[unsafe(method(mouseExited:))]
        fn exit(&self, _event: &NSEvent) {
            if self.ivars().desktop.dragging() { return; }
            let mut changed = false;
            {
                let mut a = self.ivars().anim.borrow_mut();
                if a.hover_target != HoverTarget::None {
                    a.set_hover_target(HoverTarget::None);
                    changed = true;
                }
            }
            if changed {
                self.start_or_stop_timer();
                self.setNeedsDisplay(true);
            }
            if self.ivars().state.borrow().screen == Screen::Rail {
                self.delay_hide(0.45);
            }
        }
        #[unsafe(method(hideRail:))]
        fn hide(&self, _obj: Option<&NSObject>) {
            let Some(win) = self.window() else { return };
            let p = self.convertPoint_fromView(win.mouseLocationOutsideOfEventStream(), None);
            if self.ivars().desktop.dragging() { return; }
            let size = self.canvas();
            let mut s = self.ivars().state.borrow_mut();
            if s.screen != Screen::Rail {
                return;
            }
            if self.point_in_rail_ui(&s, p, size.width, size.height) {
                return;
            }
            s.hide();
            drop(s);
            self.sync_anim_and_paint();
        }
        #[unsafe(method(tickAnim:))]
        fn tick(&self, _timer: &NSTimer) {
            let now = Instant::now();
            let dt = self
                .ivars()
                .last_tick
                .replace(Some(now))
                .map(|prev| now.duration_since(prev).as_secs_f64())
                .unwrap_or(1.0 / 120.0);

            let still_active = self.ivars().anim.borrow_mut().step(dt);
            let entering = self.advance_space_entry(now);
            let sliding = self.ivars().swipe.borrow_mut().step(dt);
            if !still_active && !entering && !sliding {
                self.stop_timer();
                self.sync_window_frame(true);
            } else {
                self.sync_window_frame(false);
            }
            self.sync_fields_visual();
            self.setNeedsDisplay(true);
        }
        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            self.ivars().swipe.replace(swipe::Swipe::default());
            self.setNeedsDisplay(true);
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            let hit = self
                .ivars()
                .hits
                .borrow()
                .iter()
                .find(|(r, _)| {
                    p.x >= r.origin.x
                        && p.x < r.origin.x + r.size.width
                        && p.y >= r.origin.y
                        && p.y < r.origin.y + r.size.height
                })
                .map(|(_, a)| *a);
            if self.can_dock() {
                let state = self.ivars().state.borrow();
                let size = self.canvas();
                if hit.is_some() || state.screen == Screen::Dot
                    || self.point_in_rail_ui(&state, p, size.width, size.height) {
                    self.begin_dock(hit.unwrap_or(Action::Refresh));
                }
            } else if let Some(Action::Slide(slider)) = hit {
                self.ivars().drag.set(Some(slider));
                self.adjust_slider(p.x, slider);
            } else if let Some(action) = hit {
                self.route_action(action);
            }
        }
        #[unsafe(method(mouseDragged:))]
        fn drag_slider(&self, event: &NSEvent) {
            if let Some(slider) = self.ivars().drag.get() {
                self.adjust_slider(self.convertPoint_fromView(event.locationInWindow(), None).x, slider);
            } else {
                self.drag_dock();
            }
        }
        #[unsafe(method(mouseUp:))]
        fn end_drag(&self, _event: &NSEvent) {
            self.ivars().drag.set(None);
            self.end_dock();
        }
        #[unsafe(method(rightMouseDown:))]
        fn menu(&self, _event: &NSEvent) {
            if matches!(
                self.ivars().state.borrow().screen,
                Screen::Dot | Screen::Rail
            ) {
                self.route_action(Action::Sidebar)
            }
        }
        #[unsafe(method(desktopChanged:))]
        fn desktop_changed(&self, _event: &NSObject) {
            self.sync_desktop(false);
        }
        #[unsafe(method(refreshRail:))]
        fn refresh(&self, _notification: &NSNotification) {
            if self.ivars().desktop.dragging() { return; }
            if matches!(
                self.ivars().state.borrow().screen,
                Screen::Dot | Screen::Rail
            ) {
                self.reload(false)
            }
            self.sync_anim_and_paint();
        }
        // Recover missed distributed notifications and expire old quotas even
        // if the helper is suspended. Never reload an unsaved settings draft.
        #[unsafe(method(checkUsage:))]
        fn check_usage(&self, _timer: &NSTimer) {
            let state = self.ivars().state.borrow();
            if !matches!(state.screen, Screen::Dot | Screen::Rail) { return; }
            let now = unsafe { libc::time(std::ptr::null_mut()) } as i64;
            let expired = state.db.live.iter().any(|m| {
                m.account.is_some_and(|q| !q.fresh(now)) ||
                m.last_account.is_some_and(|q| !q.retain_as_history(now)) ||
                m.auto_price.as_ref().is_some_and(|p| now >= p.expires || p.checked > now)
            });
            drop(state);
            if expired || self.ivars().last_write.get() != Self::usage_modified() {
                self.reload(false);
                self.sync_anim_and_paint();
            } else if self.ivars().state.borrow().screen == Screen::Rail {
                feedback::refresh(&mut self.ivars().state.borrow_mut(), self.ivars().desktop.is_owner());
                self.sync_anim_and_paint();
            }
        }
        #[unsafe(method(motionChanged:))]
        fn motion_changed(&self, _notification: &NSNotification) {
            let ws = NSWorkspace::sharedWorkspace();
            self.ivars().anim.borrow_mut().reduce_motion = ws.accessibilityDisplayShouldReduceMotion();
            if let Some(glass) = self.ivars().glass.get() {
                glass.reduced.set(ws.accessibilityDisplayShouldReduceTransparency());
            }
            self.sync_anim_and_paint();
        }
        #[unsafe(method(wakeOrDayChanged:))]
        fn wake_or_day_changed(&self, _notification: &NSNotification) {
            if matches!(
                self.ivars().state.borrow().screen,
                Screen::Dot | Screen::Rail
            ) {
                self.reload(false);
            }
            self.sync_watcher();
            self.trigger_capture_sync();
            if self.ivars().desktop.is_owner()
                && self.ivars().state.borrow().db.settings.source == Source::Live {
                std::thread::spawn(request_companion_refresh);
            }
            self.sync_anim_and_paint();
        }
        #[unsafe(method(pickCurrency:))]
        fn pick_currency(&self, sender: &NSMenuItem) {
            let idx = sender.tag();
            if idx >= 0
                && let Some(&currency) = Currency::ALL.get(idx as usize)
            {
                self.ivars()
                    .state
                    .borrow_mut()
                    .db
                    .settings
                    .set_currency(currency);
                self.sync_anim_and_paint();
            }
        }
        #[unsafe(method(updateChanged:))]
        fn update_changed(&self, _notification: &NSNotification) {
            let relaunch = {
                let guard = self.ivars().update.lock().ok();
                match guard.as_deref() {
                    Some(UpdateState::ReadyToRelaunch(path)) => Some(path.clone()),
                    _ => None,
                }
            };
            if let Some(app_path) = relaunch {
                match update::relaunch_after_exit(&app_path) {
                    Ok(()) => {
                        self.stop_timer();
                        NSApplication::sharedApplication(self.mtm()).terminate(None);
                        return;
                    }
                    Err(e) => {
                        if let Ok(mut g) = self.ivars().update.lock() {
                            *g = UpdateState::Failed(e);
                        }
                    }
                }
            }
            self.sync_anim_and_paint();
        }
    }
);

impl Rail {
    fn point_in_rail_ui(&self, s: &State, p: NSPoint, canvas_w: f64, canvas_h: f64) -> bool {
        let cy = canvas_h * 0.5;
        let left = canvas_w - anim::rail_layout(s).width;
        if p.x >= left && p.x <= canvas_w {
            if anim::is_minimal_pill(s.db.settings) {
                let half = anim::rail_pill_height(s) * 0.5;
                let top = cy - half - 4.0;
                let bot = cy + half + anim::MINIMAL_GEAR_GAP + anim::MINIMAL_GEAR_D + 6.0;
                return p.y >= top && p.y <= bot;
            }
            return (p.y - cy).abs() <= anim::rail_total_height(s) * 0.5;
        }
        // Keep the card open as the pointer crosses the gap/join while it glides.
        let a = self.ivars().anim.borrow();
        let card = glass::Shape::new(s, &a, NSSize::new(canvas_w, canvas_h)).card;
        let target = cy + a.card_slot_y.target;
        let reach = anim::card_width(s) + anim::card_gap(s);
        let beside = if desktop::card_on_right(s.db.settings) {
            p.x > canvas_w && p.x <= canvas_w + reach
        } else {
            p.x >= left - reach && p.x < left
        };
        s.open().is_some()
            && beside
            && p.y >= card.origin.y.min(target) - 6.
            && p.y <= (card.origin.y + card.size.height).max(target + a.card_h.target) + 6.
    }

    fn pointer(&self, event: &NSEvent) {
        if self.ivars().desktop.dragging() {
            return;
        }
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let size = self.canvas();
        let canvas_w = size.width;
        let canvas_h = size.height;
        let center_y = canvas_h * 0.5;

        let mut state_changed = false;
        let mut expanded_from_dot = false;
        let mut new_hover_target = HoverTarget::None;
        let mut should_cancel_hide = false;
        let mut should_delay_hide = false;

        {
            let mut s = self.ivars().state.borrow_mut();
            let a = self.ivars().anim.borrow();
            match s.screen {
                Screen::Dot => {
                    let shell_left = canvas_w - a.shell_w.value.max(24.0) - 4.0;
                    let shell_top = center_y + a.shell_top.value - 14.0;
                    let shell_bot = center_y + a.shell_top.value + a.shell_h.value + 14.0;
                    if p.x >= shell_left && p.x <= canvas_w && p.y >= shell_top && p.y <= shell_bot
                    {
                        s.screen = Screen::Rail;
                        state_changed = true;
                        expanded_from_dot = true;
                        should_cancel_hide = true;
                    }
                }
                Screen::Rail => {
                    let inside = self.point_in_rail_ui(&s, p, canvas_w, canvas_h);
                    let pill_h = anim::rail_pill_height(&s);
                    let top = center_y - pill_h * 0.5;
                    let layout = anim::rail_layout(&s);
                    let row_y = p.y - top - layout.header;
                    let minimal_pill = anim::is_minimal_pill(s.db.settings);
                    let hover = if !inside {
                        None
                    } else if p.x < canvas_w - layout.width || p.x > canvas_w {
                        s.hover
                    } else if minimal_pill {
                        let gear_cx = canvas_w - layout.width * 0.5;
                        let gear_cy =
                            top + pill_h + anim::MINIMAL_GEAR_GAP + anim::MINIMAL_GEAR_D * 0.5;
                        if (p.x - gear_cx).hypot(p.y - gear_cy) <= anim::MINIMAL_GEAR_D * 0.5 + 6.0
                        {
                            new_hover_target = HoverTarget::Gear;
                            None
                        } else if (0.0..anim::rail_slots_height(&s)).contains(&row_y) {
                            s.rail_visible().nth((row_y / layout.row) as usize)
                        } else {
                            None
                        }
                    } else if (0.0..anim::rail_slots_height(&s)).contains(&row_y) {
                        s.rail_visible().nth((row_y / layout.row) as usize)
                    } else {
                        if (top..top + layout.header).contains(&p.y) {
                            new_hover_target = if (s.db.settings.minimal && s.db.settings.compact)
                                || p.x >= canvas_w - layout.header
                            {
                                HoverTarget::Gear
                            } else {
                                HoverTarget::Refresh
                            };
                        }
                        None
                    };
                    if hover != s.hover {
                        s.hover = hover;
                        state_changed = true;
                    }
                    if inside {
                        should_cancel_hide = true;
                    } else {
                        should_delay_hide = true;
                    }
                }
                Screen::Sidebar
                | Screen::Style
                | Screen::Models
                | Screen::Costs
                | Screen::Edit(_) => {
                    let ox = canvas_w - anim::SETTINGS_WIDTH;
                    let oy = center_y - anim::SETTINGS_ORIGIN;
                    let lx = p.x - ox;
                    let ly = p.y - oy;
                    let cancel_rect = rect(SETTINGS_PAD, FOOTER_BTN_Y, CANCEL_BTN_W, FOOTER_BTN_H);
                    let save_rect = rect(SAVE_BTN_X, FOOTER_BTN_Y, SAVE_BTN_W, FOOTER_BTN_H);
                    if (lx - 366.0).hypot(ly - HEADER_Y) <= 17.0 {
                        new_hover_target = HoverTarget::Close;
                    } else if contains(save_rect, lx, ly) {
                        new_hover_target = HoverTarget::Save;
                    } else if contains(cancel_rect, lx, ly) {
                        new_hover_target = HoverTarget::Cancel;
                    } else if matches!(s.screen, Screen::Edit(_)) && contains(BACK_BTN_RECT, lx, ly)
                    {
                        new_hover_target = HoverTarget::Back;
                    } else if !matches!(s.screen, Screen::Edit(_))
                        && (SETTINGS_PAD..=SETTINGS_PAD + SETTINGS_CONTENT_W).contains(&lx)
                        && (TAB_BAR_Y..=TAB_BAR_Y + TAB_BAR_H).contains(&ly)
                    {
                        let step = (SETTINGS_CONTENT_W - 6.0) / 4.0;
                        let idx = (((lx - (SETTINGS_PAD + 3.0)) / step).floor() as isize)
                            .clamp(0, 3) as usize;
                        new_hover_target = HoverTarget::Tab(idx);
                    } else if s.screen == Screen::Sidebar {
                        if contains(pref_row_rect(0), lx, ly) {
                            new_hover_target = HoverTarget::Verbose;
                        } else if contains(pref_row_rect(2), lx, ly) {
                            new_hover_target = HoverTarget::AutoCapture;
                        } else if contains(pref_row_rect(3), lx, ly) {
                            new_hover_target = HoverTarget::Currency;
                        } else if s.error.is_empty() && contains(UPDATE_PILL_RECT, lx, ly) {
                            new_hover_target = HoverTarget::Update;
                        } else if s.error.is_empty() && contains(QUIT_BTN_RECT, lx, ly) {
                            new_hover_target = HoverTarget::Quit;
                        }
                    } else if s.screen == Screen::Style {
                        if contains(ICON_STYLE_RECT, lx, ly) {
                            new_hover_target = HoverTarget::ColoredIcons;
                        } else if s.error.is_empty() && contains(RESET_STYLE_RECT, lx, ly) {
                            new_hover_target = HoverTarget::ResetStyle;
                        }
                    } else if s.screen == Screen::Models {
                        if contains(ADD_BTN_MODELS, lx, ly) {
                            new_hover_target = HoverTarget::AddModel;
                        } else if (SETTINGS_PAD..=SETTINGS_PAD + SETTINGS_CONTENT_W).contains(&lx) {
                            for slot in 0..s.visible().len() {
                                let ry = model_row_y(slot);
                                if (ly - ry).abs() <= MODEL_ROW_HEIGHT * 0.5 {
                                    new_hover_target = if (290.0..=324.0).contains(&lx) {
                                        HoverTarget::ModelEdit(slot)
                                    } else {
                                        HoverTarget::CostRow(slot)
                                    };
                                    break;
                                }
                            }
                        }
                    } else if s.screen == Screen::Costs {
                        if contains(ADD_BTN_COSTS, lx, ly) {
                            new_hover_target = HoverTarget::AddModel;
                        } else if (SETTINGS_PAD..=SETTINGS_PAD + SETTINGS_CONTENT_W).contains(&lx) {
                            for slot in 0..s.visible().len() {
                                let ry = cost_row_y(slot);
                                if (ly - ry).abs() <= COST_ROW_HEIGHT * 0.5 {
                                    new_hover_target = HoverTarget::CostRow(slot);
                                    break;
                                }
                            }
                        }
                    } else if let Screen::Edit(index) = s.screen {
                        let safe_index = index.filter(|&i| i < s.db.models().len());
                        let layout = edit_layout(
                            safe_index.is_none(),
                            s.db.settings.source == Source::Manual,
                        );
                        if let Some(rm) = layout.remove_rect
                            && contains(rm, lx, ly)
                        {
                            new_hover_target = HoverTarget::Remove;
                        }
                    }
                }
            }
        }

        if should_cancel_hide {
            self.cancel_hide();
        } else if should_delay_hide {
            self.delay_hide(0.42);
        }

        let hover_changed = {
            let mut a = self.ivars().anim.borrow_mut();
            if a.hover_target != new_hover_target {
                a.set_hover_target(new_hover_target);
                true
            } else {
                false
            }
        };

        if state_changed {
            if expanded_from_dot {
                self.expanded();
            }
            self.sync_anim_and_paint();
        } else if hover_changed {
            self.start_or_stop_timer();
            self.setNeedsDisplay(true);
        }
    }

    fn cancel_hide(&self) {
        unsafe {
            NSObject::cancelPreviousPerformRequestsWithTarget_selector_object(
                self,
                sel!(hideRail:),
                None,
            )
        }
    }

    fn delay_hide(&self, seconds: f64) {
        self.cancel_hide();
        let obj: &NSObject = self;
        unsafe { obj.performSelector_withObject_afterDelay(sel!(hideRail:), None, seconds) }
    }

    fn start_or_stop_timer(&self) {
        if self.ivars().anim.borrow().is_idle()
            && !self.ivars().desktop.entering()
            && !self.ivars().swipe.borrow().settling()
        {
            self.stop_timer();
            return;
        }
        if self.ivars().timer.borrow().is_some() {
            return;
        }
        self.ivars().last_tick.set(Some(Instant::now()));
        let timer = unsafe {
            let t = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                1.0 / 120.0,
                self,
                sel!(tickAnim:),
                None,
                true,
            );
            t.setTolerance(0.0);
            NSRunLoop::mainRunLoop().addTimer_forMode(&t, NSRunLoopCommonModes);
            t
        };
        *self.ivars().timer.borrow_mut() = Some(timer);
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.ivars().timer.borrow_mut().take() {
            timer.invalidate();
        }
        self.ivars().last_tick.set(None);
    }

    fn sync_window_frame(&self, allow_shrink: bool) {
        let Some(window) = self.window() else { return };
        let (need_w, need_h) = self
            .ivars()
            .anim
            .borrow()
            .required_canvas(&self.ivars().state.borrow());
        let cur = window.frame();
        let (w, mut h) = if allow_shrink {
            (need_w, need_h)
        } else {
            (cur.size.width.max(need_w), cur.size.height.max(need_h))
        };
        if (h as i64) % 2 != 0 {
            h += 1.0;
        }
        let Some(bounds) = self.dock_frame(NSSize::new(w, h)) else {
            return;
        };
        let moved = (cur.origin.x - bounds.origin.x).abs() > 0.5
            || (cur.origin.y - bounds.origin.y).abs() > 0.5
            || (cur.size.width - bounds.size.width).abs() > 0.5
            || (cur.size.height - bounds.size.height).abs() > 0.5;
        if moved {
            // `display: true` repaints atomically with the frame change so content never jumps.
            window.setFrame_display(bounds, true);
        }
        let state = self.ivars().state.borrow();
        let anim = self.ivars().anim.borrow();
        let size = self.canvas();
        if let Some(glass) = self.ivars().glass.get() {
            glass.sync(&window, &state, &anim, size);
        }
        if let Some(orb) = self.ivars().orb.get() {
            orb.sync(size, &state, &anim);
        }
    }

    fn sync_anim_and_paint(&self) {
        {
            let s = self.ivars().state.borrow();
            self.ivars().anim.borrow_mut().sync(&s);
        }
        self.sync_desktop(true);
        let idle = self.ivars().anim.borrow().is_idle();
        self.sync_window_frame(idle);
        self.sync_fields_visual();
        self.start_or_stop_timer();
        self.setNeedsDisplay(true);
    }

    fn sync_fields_visual(&self) {
        let fields = self.ivars().fields.borrow();
        if fields.is_empty() {
            return;
        }
        let s = self.ivars().state.borrow();
        let has_name = match s.screen {
            Screen::Edit(i) => i.filter(|&idx| idx < s.db.models().len()).is_none(),
            _ => false,
        };
        let layout = edit_layout(has_name, s.db.settings.source == Source::Manual);
        drop(s);
        let size = self.canvas();
        let ox = size.width - anim::SETTINGS_WIDTH;
        let oy = size.height * 0.5 - anim::SETTINGS_ORIGIN;
        let a = self.ivars().anim.borrow();
        let swap = a.settings_swap.value.clamp(0.0, 1.0);
        let edit_in = if a.settings_prev.is_some() {
            anim::smoothstep(0.32, 1.0, swap)
        } else {
            1.0
        };
        let dx = if a.settings_prev.is_some() {
            a.settings_slide_dir * 8.0 * (1.0 - edit_in)
        } else {
            0.0
        };
        let alpha = (a.effective_settings_alpha() * edit_in).clamp(0.0, 1.0);
        for (field, well) in fields.iter().zip(layout.fields) {
            field.setFrame(rect(
                ox + well.origin.x + 8.0 + dx,
                oy + well.origin.y + 3.0,
                well.size.width - 16.0,
                19.0,
            ));
            field.setAlphaValue(alpha);
        }
    }

    fn show_currency_menu(&self, current: Currency) {
        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        menu.setAppearance(Some(&self.effectiveAppearance()));
        let mut selected: Option<Retained<NSMenuItem>> = None;
        for (i, &cur) in Currency::ALL.iter().enumerate() {
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(&cur.menu_label()),
                    Some(sel!(pickCurrency:)),
                    ns_string!(""),
                )
            };
            item.setTag(i as isize);
            unsafe { item.setTarget(Some(self)) };
            if cur == current {
                item.setState(NSControlStateValueOn);
                selected = Some(item.clone());
            }
            menu.addItem(&item);
        }
        let size = self.canvas();
        let ox = size.width - anim::SETTINGS_WIDTH;
        let oy = size.height * 0.5 - anim::SETTINGS_ORIGIN;
        menu.popUpMenuPositioningItem_atLocation_inView(
            selected.as_deref(),
            NSPoint::new(ox + 266.0, oy + 412.0),
            Some(self),
        );
    }

    fn trigger_update_check(&self, manual: bool) {
        let store = Arc::clone(&self.ivars().update);
        {
            let Ok(mut g) = store.lock() else { return };
            match &*g {
                UpdateState::Checking
                | UpdateState::Installing(_)
                | UpdateState::ReadyToRelaunch(_) => return,
                UpdateState::Available(_) | UpdateState::UpToDate if !manual => return,
                _ => {}
            }
            if manual {
                *g = UpdateState::Checking;
            }
        }
        if manual {
            self.setNeedsDisplay(true);
        }
        std::thread::spawn(move || {
            let next = match update::check_latest() {
                Ok(rel) if rel.version > Version::current() => UpdateState::Available(rel),
                Ok(_) => UpdateState::UpToDate,
                Err(e) => {
                    if manual {
                        UpdateState::Failed(e)
                    } else {
                        UpdateState::Idle
                    }
                }
            };
            if let Ok(mut g) = store.lock()
                && !matches!(
                    &*g,
                    UpdateState::Installing(_) | UpdateState::ReadyToRelaunch(_)
                )
            {
                *g = next;
            }
            notify_update();
        });
    }

    fn trigger_update_install(&self, rel: ReleaseInfo) {
        let store = Arc::clone(&self.ivars().update);
        {
            let Ok(mut g) = store.lock() else { return };
            if matches!(
                &*g,
                UpdateState::Installing(_) | UpdateState::ReadyToRelaunch(_)
            ) {
                return;
            }
            *g = UpdateState::Installing(format!("Downloading {}…", rel.tag));
        }
        self.setNeedsDisplay(true);
        std::thread::spawn(move || {
            let target = update::default_install_target();
            let store_progress = Arc::clone(&store);
            let outcome = update::install_release(&rel, &target, move |msg| {
                if let Ok(mut g) = store_progress.lock() {
                    *g = UpdateState::Installing(msg.to_string());
                }
                notify_update();
            });
            if let Ok(mut g) = store.lock() {
                *g = match outcome {
                    Ok(path) => UpdateState::ReadyToRelaunch(path),
                    Err(e) => UpdateState::Failed(e),
                };
            }
            notify_update();
        });
    }

    fn sync_watcher(&self) {
        if !self.ivars().desktop.is_owner() {
            return;
        }
        let enabled = self.ivars().state.borrow().db.settings.auto_capture;
        let mut slot = self.ivars().watcher.borrow_mut();
        if !enabled {
            *slot = None;
            return;
        }
        let dirs = capture::existing_watched_directories();
        if dirs.is_empty() {
            *slot = None;
            return;
        }
        if slot
            .as_ref()
            .is_some_and(|w| w.watched() == dirs.as_slice())
        {
            return;
        }
        *slot = None;
        *slot = fsevents::AgentWatcher::start(dirs);
    }

    fn refresh_on_click(&self) {
        let data = self.ivars();
        if let Some(owner) = data.desktop.owner() {
            data.anim.borrow_mut().refresh_turn.target += 1.;
            if owner.can_dock() {
                owner.refresh_on_click();
                owner.sync_anim_and_paint();
            }
            return;
        }
        // Opening the dot may already have started a local scan. Keep the
        // explicit provider refresh independent of that five-second throttle.
        if data
            .last_click_refresh
            .get()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
        {
            return;
        }
        data.last_click_refresh.set(Some(Instant::now()));
        data.anim.borrow_mut().refresh_turn.target += 1.0;
        self.reload(false);
        if data.state.borrow().db.settings.source != Source::Live {
            return;
        }
        self.sync_watcher();
        data.last_capture.set(None);
        self.trigger_capture_sync();
        std::thread::spawn(request_companion_refresh);
    }

    fn trigger_capture_sync(&self) {
        if let Some(owner) = self.ivars().desktop.owner() {
            if owner.can_dock() {
                owner.trigger_capture_sync();
            }
            return;
        }
        let enabled = self.ivars().state.borrow().db.settings.auto_capture;
        if !enabled {
            return;
        }
        let now = Instant::now();
        if let Some(prev) = self.ivars().last_capture.get()
            && now.duration_since(prev) < Duration::from_secs(5)
        {
            return;
        }
        let flag = Arc::clone(&self.ivars().capture_running);
        if flag
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        self.ivars().last_capture.set(Some(now));
        std::thread::spawn(move || {
            let result = capture::sync_default(&directory());
            flag.store(false, Ordering::Release);
            if let Ok(report) = result
                && (report.events > 0 || report.models_discovered > 0)
            {
                notify();
            }
        });
    }

    fn usage_modified() -> [Option<std::time::SystemTime>; 4] {
        let dir = directory();
        [
            "usage.json",
            "account-usage.json",
            "cursor-catalog.json",
            "pricing.json",
        ]
        .map(|name| {
            std::fs::metadata(dir.join(name))
                .and_then(|m| m.modified())
                .ok()
        })
    }

    fn reload(&self, close: bool) {
        let mut s = self.ivars().state.borrow_mut();
        let modified = Self::usage_modified();
        match storage::read(&directory()) {
            Ok(db) => {
                self.ivars().last_write.set(modified);
                let mut fresh = State::load(db, today());
                if !close {
                    fresh.screen = s.screen;
                    let retain = |idx: usize| {
                        let old = s.db.models().get(idx)?;
                        fresh
                            .rail_visible()
                            .find(|&i| fresh.db.models()[i].name == old.name)
                    };
                    (fresh.hover, fresh.pin) = (s.hover.and_then(retain), s.pin.and_then(retain));
                }
                feedback::refresh(&mut fresh, self.ivars().desktop.is_owner());
                *s = fresh;
            }
            Err(e) => {
                s.screen = Screen::Sidebar;
                s.error = e
            }
        }
    }

    fn fields(&self) {
        let data = self.ivars();
        let Some(win) = self.window() else { return };
        let mut fields = data.fields.borrow_mut();
        win.makeFirstResponder(None);
        for field in fields.drain(..) {
            field.removeFromSuperview()
        }
        let (values, layout) = {
            let s = data.state.borrow();
            if let Screen::Edit(i) = s.screen {
                let safe = i.filter(|&idx| idx < s.db.models().len());
                (
                    s.editor(safe),
                    edit_layout(safe.is_none(), s.db.settings.source == Source::Manual),
                )
            } else {
                if win.isKeyWindow() {
                    win.orderOut(None);
                    win.orderFrontRegardless();
                }
                return;
            }
        };
        let size = self.canvas();
        let ox = size.width - anim::SETTINGS_WIDTH;
        let oy = size.height * 0.5 - anim::SETTINGS_ORIGIN;
        for ((_, value), well) in values.iter().zip(layout.fields) {
            let f = NSTextField::initWithFrame(
                NSTextField::alloc(self.mtm()),
                rect(
                    ox + well.origin.x + 8.0,
                    oy + well.origin.y + 3.0,
                    well.size.width - 16.0,
                    19.0,
                ),
            );
            f.setEditable(true);
            f.setSelectable(true);
            f.setBezeled(false);
            f.setBordered(false);
            f.setDrawsBackground(false);
            f.setFocusRingType(NSFocusRingType::None);
            f.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(
                12.5, 0.0,
            )));
            f.setTextColor(Some(&NSColor::labelColor()));
            f.setUsesSingleLineMode(true);
            f.setStringValue(&NSString::from_str(value));
            f.setAlphaValue(0.0);
            self.addSubview(&f);
            fields.push(f)
        }
        for i in 0..fields.len() {
            unsafe { fields[i].setNextKeyView(Some(&fields[(i + 1) % fields.len()])) }
        }
        drop(fields);
        self.sync_fields_visual();
        win.makeKeyAndOrderFront(None);
        if let Some(first) = data.fields.borrow().first() {
            win.makeFirstResponder(Some(first));
        }
    }

    fn adjust_slider(&self, x: f64, slider: Slider) {
        let right = self.canvas().width;
        let mut s = self.ivars().state.borrow_mut();
        if s.screen != Screen::Style || !s.db.settings.appearance.glass {
            return;
        }
        let style = &mut s.db.settings.appearance;
        let value = match slider {
            Slider::Transparency => &mut style.transparency,
            Slider::Blur => &mut style.blur,
        };
        let new = slider.value_at(x, right);
        if new == *value {
            return;
        }
        *value = new;
        drop(s);
        self.sync_window_frame(false);
        self.setNeedsDisplay(true);
    }

    fn action(&self, a: Action) {
        let data = self.ivars();
        if matches!(a, Action::Quit) {
            self.stop_timer();
            *data.watcher.borrow_mut() = None;
            NSApplication::sharedApplication(self.mtm()).terminate(None);
            return;
        }
        self.cancel_hide();
        let mut s = data.state.borrow_mut();
        let before = s.screen;
        let mut close = false;
        s.error.clear();
        if !matches!(a, Action::Remove) {
            s.confirm = false
        }
        match a {
            Action::Refresh => s.screen = Screen::Rail,
            Action::Pin(i) => s.pin = if s.pin == Some(i) { None } else { Some(i) },
            Action::Page(_)
            | Action::Sidebar
            | Action::Style
            | Action::Models
            | Action::Costs
            | Action::Panel(_) => {
                s.navigate(a);
                if s.panel == SettingsPanel::Insights {
                    s.insights = crate::insights::snapshot(&s, storage::now());
                }
            }
            Action::Slide(_) => return,
            Action::ResetStyle => {
                let defaults = Settings::default();
                let prefs = &mut s.db.settings;
                prefs.appearance = defaults.appearance;
                prefs.minimal = defaults.minimal;
                prefs.compact = defaults.compact;
            }
            Action::ColoredIcons => s.db.settings.appearance.colored_icons ^= true,
            Action::SetDetail(detail) => s.detail = detail,
            Action::CursorFilter(cursor) => {
                s.cursor_filter = cursor;
                s.costs_page = 0;
            }
            Action::Edit(i) => {
                if i.is_none() && s.browsing_cursor() {
                    s.cursor_filter = false;
                    s.costs_page = 0;
                }
                if matches!(before, Screen::Models | Screen::Costs) {
                    s.edit_return = Some(before);
                }
                s.screen = Screen::Edit(i);
            }
            Action::Currency => {
                let current = s.db.settings.currency();
                drop(s);
                self.show_currency_menu(current);
                return;
            }
            Action::AutoCapture => {
                s.db.settings.auto_capture = !s.db.settings.auto_capture;
                if s.db.settings.auto_capture && s.db.settings.source != Source::Live {
                    s.db.settings.source = Source::Live;
                    s.costs_page = 0;
                }
            }
            Action::Alerts => s.db.settings.notifications ^= true,
            Action::GroupLimits => s.db.settings.group_quotas ^= true,
            Action::SmartOrb => s.db.settings.smart_orb ^= true,
            Action::Focus => s.db.settings.focus_mode ^= true,
            Action::Shortcut => s.db.settings.shortcut ^= true,
            Action::SpendChart(value) => s.chart_spend = value,
            Action::ChartDay(index) => s.chart_day = (s.chart_day != Some(index)).then_some(index),
            Action::NextDisplay => {
                let screens = desktop::screens(self.mtm());
                let next = screens
                    .iter()
                    .position(|(id, _)| *id == s.db.settings.monitor_id)
                    .map_or(0, |i| (i + 1) % screens.len().max(1));
                if let Some((id, _)) = screens.get(next) {
                    s.db.settings.monitor_id = *id;
                    s.db.settings.monitors = Monitors::Preferred;
                }
            }
            Action::Verbose => {
                s.db.settings.verbose = !s.db.settings.verbose;
            }
            Action::ToggleModel(i) => {
                if let Err(e) = s.toggle_listed(i) {
                    s.error = e;
                }
            }
            Action::Update => {
                drop(s);
                let current = self
                    .ivars()
                    .update
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                match current {
                    UpdateState::Available(rel) => self.trigger_update_install(rel),
                    UpdateState::Idle | UpdateState::UpToDate | UpdateState::Failed(_) => {
                        self.trigger_update_check(true)
                    }
                    UpdateState::Checking
                    | UpdateState::Installing(_)
                    | UpdateState::ReadyToRelaunch(_) => {}
                }
                return;
            }
            Action::Select(row, index) => {
                let prefs = &mut s.db.settings;
                match row {
                    0 => prefs.display = [Display::Percent, Display::Money, Display::Tokens][index],
                    1 => {
                        prefs.source = [Source::Live, Source::Manual][index];
                        s.costs_page = 0;
                    }
                    3 => prefs.appearance.glass = index == 0,
                    4 => prefs.appearance.tint = [Tint::System, Tint::Light, Tint::Dark][index],
                    5 => {
                        prefs.minimal = index != 0;
                        prefs.compact = index == 2;
                    }
                    6 => prefs.sort = [RailSort::Manual, RailSort::Recent, RailSort::Urgent][index],
                    7 => prefs.edge = [Edge::Left, Edge::Top, Edge::Right][index],
                    8 => {
                        prefs.monitors = [
                            Monitors::Primary,
                            Monitors::Follow,
                            Monitors::Preferred,
                            Monitors::All,
                        ][index];
                        if prefs.monitors == Monitors::Preferred
                            && prefs.monitor_id == 0
                            && let Some((id, _)) = desktop::screens(self.mtm()).first()
                        {
                            prefs.monitor_id = *id;
                        }
                    }
                    _ => prefs.period = [Period::Today, Period::Week, Period::Month][index],
                }
            }
            Action::Remove => {
                if let Screen::Edit(Some(i)) = before {
                    if s.confirm {
                        let model = s.db.models_mut().remove(i);
                        if s.db.settings.source == Source::Live {
                            s.removals.push(model.name)
                        }
                        s.costs_page = s.costs_page.min(s.costs_pages() - 1);
                        s.confirm = false;
                        s.screen = s.edit_return.unwrap_or(Screen::Costs);
                    } else {
                        s.confirm = true
                    }
                }
            }
            Action::Save => {
                if let Screen::Edit(i) = before {
                    let values: Vec<_> = data
                        .fields
                        .borrow()
                        .iter()
                        .map(|f| f.stringValue().to_string())
                        .collect();
                    match s.apply(i, &values) {
                        Ok(()) => s.screen = s.edit_return.unwrap_or(Screen::Costs),
                        Err(e) => s.error = e,
                    }
                } else {
                    match storage::update(&directory(), |db| {
                        s.save_into(db);
                        Ok(())
                    }) {
                        Ok(_) => close = true,
                        Err(e) => s.error = e,
                    }
                }
            }
            Action::Cancel => {
                if matches!(before, Screen::Edit(_)) {
                    s.screen = s.edit_return.unwrap_or(Screen::Costs)
                } else {
                    close = true
                }
            }
            Action::Quit => unreachable!(),
        }
        let entered_settings = matches!(before, Screen::Dot | Screen::Rail)
            && matches!(
                s.screen,
                Screen::Sidebar | Screen::Models | Screen::Costs | Screen::Style
            );
        let rebuild = before != s.screen
            && (matches!(before, Screen::Edit(_)) || matches!(s.screen, Screen::Edit(_)));
        drop(s);
        if matches!(a, Action::Refresh | Action::Pin(_)) {
            self.refresh_on_click();
        }
        if close {
            self.reload(true);
            self.sync_watcher();
            if matches!(a, Action::Save) {
                self.trigger_capture_sync();
            }
            self.delay_hide(0.70);
        }
        self.sync_anim_and_paint();
        if entered_settings {
            self.trigger_update_check(false);
            self.trigger_capture_sync();
        }
        if rebuild {
            self.fields()
        }
    }
}

fn edit_menu(app: &NSApplication, mtm: MainThreadMarker) {
    let menu = NSMenu::new(mtm);
    let edit = NSMenu::new(mtm);
    let item = NSMenuItem::new(mtm);
    item.setSubmenu(Some(&edit));
    menu.addItem(&item);
    for (title, key, action) in [
        ("Cut", "x", sel!(cut:)),
        ("Copy", "c", sel!(copy:)),
        ("Paste", "v", sel!(paste:)),
        ("Select All", "a", sel!(selectAll:)),
    ] {
        unsafe {
            edit.addItemWithTitle_action_keyEquivalent(
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            );
        }
    }
    app.setMainMenu(Some(&menu));
}

fn new_panel(mtm: MainThreadMarker, data: Data) -> (Retained<Panel>, Retained<Rail>) {
    let window: Retained<Panel> = unsafe {
        msg_send![Panel::alloc(mtm),
        initWithContentRect:rect(0.,0.,anim::HANDLE_WIDTH,anim::HANDLE_CANVAS),
        styleMask:NSWindowStyleMask::NonactivatingPanel,
        backing:NSBackingStoreType::Buffered,
        defer:false]
    };
    unsafe { window.setReleasedWhenClosed(false) }
    window.setHidesOnDeactivate(false);
    window.setBecomesKeyOnlyIfNeeded(true);
    window.setLevel(NSStatusWindowLevel);
    window.setOpaque(false);
    window.setHasShadow(false);
    window.setBackgroundColor(Some(&NSColor::clearColor()));
    // A stationary all-Spaces panel is composited back at full strength
    // before the Space notification arrives. Move this one panel instead.
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
    window.setCollectionBehavior(
        NSWindowCollectionBehavior::MoveToActiveSpace
            | NSWindowCollectionBehavior::CanJoinAllApplications
            | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Transient
            | NSWindowCollectionBehavior::IgnoresCycle,
    );
    window.setAcceptsMouseMovedEvents(true);
    let rail = Rail::alloc(mtm).set_ivars(data);
    let rail: Retained<Rail> = unsafe {
        msg_send![super(rail), initWithFrame:rect(0.,0.,anim::HANDLE_WIDTH,anim::HANDLE_CANVAS)]
    };
    rail.ivars()
        .glass
        .get_or_init(|| glass::Glass::install(&window, &rail));
    rail.ivars().orb.get_or_init(|| orb::Orb::attach(&rail));
    let opts = NSTrackingAreaOptions::ActiveAlways
        | NSTrackingAreaOptions::InVisibleRect
        | NSTrackingAreaOptions::MouseEnteredAndExited
        | NSTrackingAreaOptions::MouseMoved;
    // Window retains the rail, which owns its tracking area for the app's lifetime.
    unsafe {
        let area = NSTrackingArea::initWithRect_options_owner_userInfo(
            NSTrackingArea::alloc(),
            NSRect::ZERO,
            opts,
            Some(&rail),
            None,
        );
        rail.addTrackingArea(&area);
    }
    (window, rail)
}

pub fn launch() {
    let mtm = MainThreadMarker::new().unwrap();
    let (app, _window) = autoreleasepool(|_| {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        edit_menu(&app, mtm);
        let (window, rail) = new_panel(mtm, Data::default());
        unsafe {
            let check = NSTimer::timerWithTimeInterval_target_selector_userInfo_repeats(
                30.0,
                &rail,
                sel!(checkUsage:),
                None,
                true,
            );
            check.setTolerance(3.0);
            NSRunLoop::mainRunLoop().addTimer_forMode(&check, NSRunLoopCommonModes);
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &rail,
                sel!(refreshRail:),
                Some(channel()),
                None,
            );
            NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &rail,
                sel!(updateChanged:),
                Some(update_channel()),
                None,
            );
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &rail,
                sel!(wakeOrDayChanged:),
                Some(NSCalendarDayChangedNotification),
                None,
            );
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &rail,
                sel!(desktopChanged:),
                Some(NSApplicationDidChangeScreenParametersNotification),
                None,
            );
            for name in [
                NSWorkspaceActiveSpaceDidChangeNotification,
                NSWorkspaceDidActivateApplicationNotification,
            ] {
                NSWorkspace::sharedWorkspace()
                    .notificationCenter()
                    .addObserver_selector_name_object(
                        &rail,
                        sel!(desktopChanged:),
                        Some(name),
                        None,
                    );
            }
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    &rail,
                    sel!(motionChanged:),
                    Some(NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification),
                    None,
                );
            NSWorkspace::sharedWorkspace()
                .notificationCenter()
                .addObserver_selector_name_object(
                    &rail,
                    sel!(wakeOrDayChanged:),
                    Some(NSWorkspaceDidWakeNotification),
                    None,
                );
        }
        rail.ivars().anim.borrow_mut().reduce_motion =
            NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        rail.reload(true);
        rail.sync_watcher();
        rail.sync_anim_and_paint();
        rail.trigger_capture_sync();
        rail.delay_hide(3.0);
        (app, window)
    });
    app.run();
}
