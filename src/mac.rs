use objc2::AnyThread;
mod draw;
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

const COST_ROW_HEIGHT: f64 = 27.0;
fn cost_row_y(slot: usize) -> f64 {
    100.0 + slot as f64 * COST_ROW_HEIGHT
}

fn anchored_frame(screen_frame: NSRect, w: f64, h: f64) -> NSRect {
    let right = screen_frame.origin.x + screen_frame.size.width;
    let cy = (screen_frame.origin.y + screen_frame.size.height * 0.5).round();
    rect(right - w, (cy - h * 0.5).round(), w, h)
}

#[derive(Clone, Copy)]
enum Action {
    Pin(usize),
    Page(isize),
    Sidebar,
    Costs,
    Edit(Option<usize>),
    Cancel,
    Save,
    Currency,
    AutoCapture,
    Verbose,
    ToggleModel(usize),
    Update,
    Detail,
    Select(usize, usize),
    Quit,
    Remove,
}

#[derive(Default)]
struct Data {
    state: RefCell<State>,
    anim: RefCell<Anim>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    last_tick: Cell<Option<Instant>>,
    fields: RefCell<Vec<Retained<NSTextField>>>,
    icons: RefCell<draw::Icons>,
    hits: RefCell<Vec<(NSRect, Action)>>,
    update: Arc<Mutex<UpdateState>>,
    last_capture: Cell<Option<Instant>>,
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
        #[unsafe(method(drawRect:))]
        fn draw(&self, dirty: NSRect) {
            NSColor::clearColor().setFill();
            NSRectFillUsingOperation(dirty, NSCompositingOperation::Copy);
            let data = self.ivars();
            let bounds = self.bounds();
            let update = data
                .update
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            draw::Canvas {
                icons: &mut data.icons.borrow_mut(),
                hits: &mut data.hits.borrow_mut(),
                canvas_w: bounds.size.width,
                canvas_h: bounds.size.height,
            }
            .paint(&data.state.borrow(), &data.anim.borrow(), &update);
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
            let bounds = self.bounds();
            let mut s = self.ivars().state.borrow_mut();
            if s.screen != Screen::Rail {
                return;
            }
            if self.point_in_rail_ui(&s, p, bounds.size.width, bounds.size.height) {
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
            if !still_active {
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
            if let Some(action) = hit {
                self.action(action)
            }
        }
        #[unsafe(method(rightMouseDown:))]
        fn menu(&self, _event: &NSEvent) {
            if matches!(
                self.ivars().state.borrow().screen,
                Screen::Dot | Screen::Rail
            ) {
                self.action(Action::Sidebar)
            }
        }
        #[unsafe(method(refreshRail:))]
        fn refresh(&self, _notification: &NSNotification) {
            if matches!(
                self.ivars().state.borrow().screen,
                Screen::Dot | Screen::Rail
            ) {
                self.reload(false)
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
        let center_y = canvas_h * 0.5;
        let rh = anim::rail_total_height(s);
        let rail_top = center_y - rh * 0.5 + 24.0;
        let rail_bottom = center_y + rh * 0.5 - 80.0;
        let gear_cx = canvas_w - 34.0;
        let gear_cy = center_y + rh * 0.5 - 39.0;

        if p.x >= canvas_w - 68.0
            && p.x <= canvas_w
            && p.y >= rail_top - 10.0
            && p.y <= rail_bottom + 10.0
        {
            return true;
        }
        if (p.x - gear_cx).hypot(p.y - gear_cy) <= 25.0 {
            return true;
        }
        if s.open().is_some() {
            let a = self.ivars().anim.borrow();
            let (cw, ch) = anim::card_dimensions(s.db.settings.verbose);
            let y0 = rail_top + a.card_slot_y.value.min(a.card_slot_y.target) - 6.0;
            let y1 = rail_top + a.card_slot_y.value.max(a.card_slot_y.target) + ch + 6.0;
            if p.x >= canvas_w - 68.0 - cw && p.x < canvas_w - 68.0 && p.y >= y0 && p.y <= y1 {
                return true;
            }
        }
        false
    }

    fn pointer(&self, event: &NSEvent) {
        let p = self.convertPoint_fromView(event.locationInWindow(), None);
        let bounds = self.bounds();
        let canvas_w = bounds.size.width;
        let canvas_h = bounds.size.height;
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
                    let rh = anim::rail_total_height(&s);
                    let pitch = anim::rail_slot_pitch(&s);
                    let (cw, ch) = anim::card_dimensions(s.db.settings.verbose);
                    let rail_top = center_y - rh * 0.5 + 24.0;
                    let slots_h = anim::rail_slots_height(&s);
                    let rail_bottom = center_y + rh * 0.5 - 80.0;
                    let gear_cx = canvas_w - 34.0;
                    let gear_cy = center_y + rh * 0.5 - 39.0;
                    let over_gear = (p.x - gear_cx).hypot(p.y - gear_cy) <= 24.0;

                    let (hover, inside) = if p.x >= canvas_w - 68.0
                        && p.x <= canvas_w
                        && p.y >= rail_top
                        && p.y < rail_top + slots_h
                    {
                        let slot = ((p.y - rail_top) / pitch) as usize;
                        (s.rail_visible().nth(slot), true)
                    } else if s.open().is_some()
                        && p.x >= canvas_w - 68.0 - cw
                        && p.x < canvas_w - 68.0
                        && p.y >= rail_top + a.card_slot_y.value.min(a.card_slot_y.target) - 6.0
                        && p.y
                            <= rail_top + a.card_slot_y.value.max(a.card_slot_y.target) + ch + 6.0
                    {
                        (s.hover, true)
                    } else if over_gear
                        || (p.x >= canvas_w - 68.0
                            && p.x <= canvas_w
                            && p.y >= rail_top - 12.0
                            && p.y <= rail_bottom + 12.0)
                    {
                        (None, true)
                    } else {
                        (None, false)
                    };

                    if over_gear {
                        new_hover_target = HoverTarget::Gear;
                    }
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
                Screen::Sidebar | Screen::Costs | Screen::Edit(_) => {
                    let ox = canvas_w - 360.0;
                    let oy = center_y - 272.0;
                    let lx = p.x - ox;
                    let ly = p.y - oy;
                    if (lx - 326.0).hypot(ly - 511.0) <= 24.0 {
                        new_hover_target = HoverTarget::Gear;
                    } else if (lx - 326.0).hypot(ly - 51.0) <= 18.0 {
                        new_hover_target = HoverTarget::Close;
                    } else if (16.0..=344.0).contains(&lx) && (421.0..=466.0).contains(&ly) {
                        new_hover_target = HoverTarget::Save;
                    } else if s.screen == Screen::Sidebar
                        && (14.0..=346.0).contains(&lx)
                        && (270.0..=298.0).contains(&ly)
                    {
                        new_hover_target = HoverTarget::AutoCapture;
                    } else if s.screen == Screen::Sidebar
                        && (14.0..=346.0).contains(&lx)
                        && (300.0..=328.0).contains(&ly)
                    {
                        new_hover_target = HoverTarget::Verbose;
                    } else if s.screen == Screen::Sidebar
                        && (14.0..=214.0).contains(&lx)
                        && (341.0..=374.0).contains(&ly)
                    {
                        new_hover_target = HoverTarget::Currency;
                    } else if s.screen == Screen::Sidebar
                        && (14.0..=346.0).contains(&lx)
                        && (378.0..=410.0).contains(&ly)
                    {
                        new_hover_target = HoverTarget::Update;
                    } else if s.screen == Screen::Costs && (12.0..=348.0).contains(&lx) {
                        for slot in 0..s.visible().len() {
                            let ry = cost_row_y(slot);
                            if (ly - ry).abs() <= COST_ROW_HEIGHT / 2.0 {
                                new_hover_target = HoverTarget::CostRow(slot);
                                break;
                            }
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
            self.sync_anim_and_paint();
            if expanded_from_dot {
                self.sync_watcher();
                self.trigger_capture_sync();
            }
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
        if self.ivars().anim.borrow().is_idle() {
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
        let Some(screen) = NSScreen::screens(self.mtm()).firstObject() else {
            return;
        };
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
        let bounds = anchored_frame(screen.visibleFrame(), w, h);
        let moved = (cur.origin.x - bounds.origin.x).abs() > 0.5
            || (cur.origin.y - bounds.origin.y).abs() > 0.5
            || (cur.size.width - bounds.size.width).abs() > 0.5
            || (cur.size.height - bounds.size.height).abs() > 0.5;
        if moved {
            // `display: true` repaints atomically with the frame change so content never jumps.
            window.setFrame_display(bounds, true);
        }
    }

    fn sync_anim_and_paint(&self) {
        {
            let s = self.ivars().state.borrow();
            self.ivars().anim.borrow_mut().sync(&s);
        }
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
        let bounds = self.bounds();
        let ox = bounds.size.width - 360.0;
        let oy = bounds.size.height * 0.5 - 272.0;
        let a = self.ivars().anim.borrow();
        let swap = a.settings_swap.value.clamp(0.0, 1.0);
        let edit_in = if a.settings_prev.is_some() {
            anim::smoothstep(0.32, 1.0, swap)
        } else {
            1.0
        };
        let dx = if a.settings_prev.is_some() {
            a.settings_slide_dir * 10.0 * (1.0 - edit_in)
        } else {
            0.0
        };
        let alpha = (a.effective_settings_alpha() * edit_in).clamp(0.0, 1.0);
        for (i, field) in fields.iter().enumerate() {
            field.setFrame(rect(
                ox + 169.0 + dx,
                oy + 76.0 + 30.0 * i as f64,
                164.0,
                21.0,
            ));
            field.setAlphaValue(alpha);
        }
    }

    fn show_currency_menu(&self, current: Currency) {
        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        if let Some(dark) = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }) {
            menu.setAppearance(Some(&dark));
        }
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
        let bounds = self.bounds();
        let ox = bounds.size.width - 360.0;
        let oy = bounds.size.height * 0.5 - 272.0;
        menu.popUpMenuPositioningItem_atLocation_inView(
            selected.as_deref(),
            NSPoint::new(ox + 18.0, oy + 358.0),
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

    fn trigger_capture_sync(&self) {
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

    fn reload(&self, close: bool) {
        let mut s = self.ivars().state.borrow_mut();
        match storage::read(&directory()) {
            Ok(db) => {
                let mut fresh = State::load(db, today());
                if !close {
                    fresh.screen = s.screen;
                    fresh.hover = s.hover;
                    fresh.pin = s.pin;
                }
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
        let values = {
            let s = data.state.borrow();
            if let Screen::Edit(i) = s.screen {
                s.editor(i)
            } else {
                if win.isKeyWindow() {
                    win.orderOut(None);
                    win.orderFrontRegardless();
                }
                return;
            }
        };
        let bounds = self.bounds();
        let ox = bounds.size.width - 360.0;
        let oy = bounds.size.height * 0.5 - 272.0;
        for (i, (_, value)) in values.iter().enumerate() {
            let f = NSTextField::initWithFrame(
                NSTextField::alloc(self.mtm()),
                rect(ox + 169.0, oy + 76.0 + 30.0 * i as f64, 164.0, 21.0),
            );
            f.setEditable(true);
            f.setSelectable(true);
            f.setBezeled(false);
            f.setBordered(false);
            f.setDrawsBackground(false);
            f.setFont(Some(&NSFont::systemFontOfSize(13.0)));
            f.setTextColor(Some(&NSColor::whiteColor()));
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
            Action::Pin(i) => s.pin = if s.pin == Some(i) { None } else { Some(i) },
            Action::Page(dir) => s.change_page(dir),
            Action::Sidebar => s.screen = Screen::Sidebar,
            Action::Costs => s.screen = Screen::Costs,
            Action::Detail => s.detail = !s.detail,
            Action::Edit(i) => s.screen = Screen::Edit(i),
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
            Action::Verbose => {
                s.db.settings.verbose = !s.db.settings.verbose;
            }
            Action::ToggleModel(i) => {
                if let Err(e) = s.toggle_rail_visibility(i) {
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
                        s.screen = Screen::Costs;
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
                        Ok(()) => s.screen = Screen::Costs,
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
                    s.screen = Screen::Costs
                } else {
                    close = true
                }
            }
            Action::Quit => unreachable!(),
        }
        let entered_settings =
            matches!(before, Screen::Dot | Screen::Rail) && matches!(s.screen, Screen::Sidebar);
        let rebuild = before != s.screen
            && (matches!(before, Screen::Edit(_)) || matches!(s.screen, Screen::Edit(_)));
        drop(s);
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

pub fn launch() {
    let mtm = MainThreadMarker::new().unwrap();
    let (app, _window) = autoreleasepool(|_| {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        edit_menu(&app, mtm);
        let window: Retained<Panel> = unsafe {
            msg_send![Panel::alloc(mtm),
            initWithContentRect:rect(0.,0.,68.,374.),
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
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        window.setAcceptsMouseMovedEvents(true);
        let rail = Rail::alloc(mtm).set_ivars(Data::default());
        let rail: Retained<Rail> =
            unsafe { msg_send![super(rail), initWithFrame:rect(0.,0.,68.,374.)] };
        window.setContentView(Some(&rail));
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
                sel!(refreshRail:),
                Some(NSApplicationDidChangeScreenParametersNotification),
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
        rail.reload(true);
        rail.sync_watcher();
        rail.sync_anim_and_paint();
        rail.trigger_capture_sync();
        window.orderFrontRegardless();
        rail.delay_hide(3.0);
        (app, window)
    });
    app.run();
}
