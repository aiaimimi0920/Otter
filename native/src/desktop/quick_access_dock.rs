//! Central thread-local coordinator for Quick Access (Scheme A multi-card stack).
//! Never holds `DOCK` RefCell borrows across HWND creation, `UpdateLayeredWindow`, `ShowWindow`, `DestroyWindow`, or OLE drag loops.
pub(super) use super::quick_access_card::Receipt;
use super::{
    image::Image,
    quick_access_actions::{CopyWorker, DockAction, DragController, QrScanner, RecycleItem},
    quick_access_card::CardWindow,
    quick_access_ear::{EarWindow, TipWindow},
    quick_access_input::{self as input, CardButton, CardHit},
    quick_access_paint::{build_thumbnail, CardSpec, ThumbData},
    State,
};
use crate::workspace_id::UnitId;
use otter_core::{
    quick_access_model::{DockModel, WorkArea},
    wave3_prefs::QuickAccessPrefs,
};
use std::{cell::RefCell, collections::VecDeque, time::Instant};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
    UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_NOREPEAT, VK_ESCAPE},
    UI::WindowsAndMessaging::*,
};

pub(super) struct QuickAccessItem {
    pub id: u64,
    pub unit: UnitId,
    pub image: Image,
    pub thumb: Option<ThumbData>,
    pub origin: POINT,
    pub meta: Option<super::capture_window_meta::Meta>,
    session_meta: Option<serde_json::Value>,
    pub qr_text: Option<String>,
    delivery: Option<(Instant, CardButton)>,
    notice: Option<(std::rc::Rc<Receipt>, Option<Instant>)>,
}

struct PressState {
    item_id: u64,
    hit: CardHit,
    start: POINT,
    drag_started: bool,
}

struct DockState {
    protected: bool,
    epoch: Instant,
    next_id: u64,
    model: DockModel,
    items: Vec<QuickAccessItem>,
    cards: Vec<CardWindow>,
    ear: EarWindow,
    tip: TipWindow,
    anchor: POINT,
    hover_card_id: Option<u64>,
    escape: HoverEscape,
    hover_hit: Option<CardHit>,
    hover_ear: bool,
    menu_open: bool,
    ocr_active: bool,
    syncing: bool,
    resync: bool,
    press: Option<PressState>,
    qr: QrScanner,
    copy: CopyWorker,
    drag: DragController,
    actions: VecDeque<DockAction>,
    recycles: VecDeque<RecycleItem>,
}

impl Default for DockState {
    fn default() -> Self {
        Self {
            epoch: Instant::now(),
            next_id: 1,
            model: DockModel::default(),
            protected: true,
            items: Vec::new(),
            cards: Vec::new(),
            ear: EarWindow::default(),
            tip: TipWindow::default(),
            anchor: POINT::default(),
            hover_card_id: None,
            escape: HoverEscape::default(),
            hover_hit: None,
            hover_ear: false,
            menu_open: false,
            ocr_active: false,
            syncing: false,
            resync: false,
            press: None,
            qr: QrScanner::default(),
            copy: CopyWorker::default(),
            drag: DragController::default(),
            actions: VecDeque::new(),
            recycles: VecDeque::new(),
        }
    }
}

// The cards do not activate. Only borrow Esc while a particular card is under
// the pointer; a queued message from a previous hover must never delete its successor.
#[derive(Default)]
struct HoverEscape {
    owner: Option<HWND>,
    generation: i32,
}

impl HoverEscape {
    fn release(&mut self) {
        if let Some(hwnd) = self.owner.take() {
            if let Err(err) = unsafe { UnregisterHotKey(Some(hwnd), self.generation) } {
                eprintln!("native-qa-escape-cleanup: {err}");
            }
        }
    }

    unsafe fn bind(&mut self, hwnd: HWND) {
        self.release();
        self.generation = self.generation % 0xbfff + 1;
        match RegisterHotKey(
            Some(hwnd),
            self.generation,
            MOD_NOREPEAT,
            VK_ESCAPE.0.into(),
        ) {
            Ok(()) => self.owner = Some(hwnd),
            Err(err) => eprintln!("native-qa-escape-unavailable: {err}"),
        }
    }
}

pub(super) unsafe fn on_card_hotkey(
    hwnd: HWND,
    item: u64,
    wp: WPARAM,
    lp: LPARAM,
    under_pointer: HWND,
) {
    let payload = lp.0 as u32;
    if payload >> 16 != u32::from(VK_ESCAPE.0) || payload & 0xffff & !MOD_NOREPEAT.0 != 0 {
        return;
    }
    let changed = DOCK.with_borrow_mut(|d| {
        if d.escape.owner != Some(hwnd)
            || d.escape.generation as usize != wp.0
            || d.hover_card_id != Some(item)
            || d.menu_open
            || d.model.is_suspended()
            || d.drag.is_busy()
            || d.press.is_some()
            || d.syncing
        {
            return false;
        }
        if under_pointer != hwnd || !IsWindowVisible(hwnd).as_bool() {
            d.clear_card_hover();
            return true;
        }
        events::dispatch_button(d, item, CardButton::Delete, false)
    });
    if changed {
        sync_windows();
        wake_app();
    }
}

impl DockState {
    fn has_progress(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.notice.as_ref().is_some_and(|(r, _)| r.pending()))
    }

    fn now_ms(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }

    fn clear_card_hover(&mut self) {
        self.escape.release();
        self.hover_card_id = None;
        self.hover_hit = None;
        self.model.set_hover_card(false, self.now_ms());
    }

    fn take_item(&mut self, id: u64) -> Option<QuickAccessItem> {
        let pos = self.items.iter().position(|it| it.id == id)?;
        if self.hover_card_id == Some(id) {
            self.clear_card_hover();
        }
        if self.press.as_ref().is_some_and(|p| p.item_id == id) {
            self.press = None;
        }
        self.qr.cancel_id(id);
        Some(self.items.remove(pos))
    }

    fn recycle_id(&mut self, id: u64) {
        if let Some(item) = self.take_item(id) {
            self.recycles.push_back(RecycleItem {
                unit: item.unit,
                image: item.image,
                origin: item.origin,
            });
        }
    }
}

thread_local! {
    static DOCK: RefCell<DockState> = RefCell::new(DockState::default());
}

/// RAII capture-suspension guard: hides every Quick Access HWND and freezes the shared countdown.
pub(super) struct CaptureSuspendGuard;

impl CaptureSuspendGuard {
    pub(super) fn enter() -> Self {
        suspend_for_capture();
        Self
    }
}

impl Drop for CaptureSuspendGuard {
    fn drop(&mut self) {
        resume_after_capture();
    }
}

pub(super) fn suspend_for_capture() {
    DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        d.model.suspend(now);
        d.clear_card_hover();
        d.hover_ear = false;
        d.model.set_hover_ear(false, now);
    });
    sync_windows();
}

pub(super) fn resume_after_capture() {
    DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        d.model.resume(now);
    });
    sync_windows();
}

unsafe fn monitor_work_and_dpi(anchor: POINT) -> (WorkArea, u32) {
    let mon = MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let rc = if GetMonitorInfoW(mon, &mut info).as_bool() {
        info.rcWork
    } else {
        RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN).max(1),
            bottom: GetSystemMetrics(SM_CYSCREEN).max(1),
        }
    };
    // The ear can still be on the previous display when a capture changes the anchor.
    let (mut dx, mut dy) = (96, 96);
    let dpi = if GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy).is_ok() {
        dx.clamp(96, 768)
    } else {
        96
    };
    (
        WorkArea {
            left: rc.left,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        },
        dpi,
    )
}

unsafe fn wake_app() {
    let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
}

pub(super) use super::quick_access_actions::enqueue;

pub(super) unsafe fn enqueue_with_source(
    session_meta: Option<serde_json::Value>,
    state: &State,
    image: Image,
    origin: POINT,
    remember_rect: Option<RECT>,
    meta: Option<super::capture_window_meta::Meta>,
) -> windows::core::Result<()> {
    let unit = super::document_state::new_unit_id()?;
    // Always preserve every Quick Access capture in Ctrl+H Capture History immediately on enqueue.
    let last_region = remember_rect.and_then(|r| {
        super::capture_monitors::remember(
            POINT {
                x: r.left,
                y: r.top,
            },
            r.right.abs_diff(r.left),
            r.bottom.abs_diff(r.top),
        )
    });
    let source_app = meta
        .as_ref()
        .and_then(|m| crate::capture_history::normalize_source_app(&m.app));
    {
        let mut hist = state.capture_history.borrow_mut();
        hist.capture_with_source(
            super::capture_history_ui::CaptureLane::QuickAccess,
            unit.to_string(),
            image.clone(),
            Some([origin.x, origin.y]),
            last_region.as_ref(),
            source_app,
        )
        .ok_or_else(|| {
            windows::core::Error::new(
                windows::core::HRESULT::from_win32(ERROR_BUSY.0),
                crate::ui_text::text("capture-history-busy"),
            )
        })?;
        if let Some(last) = last_region {
            hist.record_region(last);
        }
    }
    let thumb = build_thumbnail(&image);
    let qr_img = image.clone();
    DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        let id = d.next_id;
        d.protected = state.force_redaction();
        d.next_id = d.next_id.saturating_add(1);
        d.clear_card_hover();
        d.anchor = origin;
        d.items.insert(
            0,
            QuickAccessItem {
                id,
                unit,
                image,
                thumb,
                origin,
                meta,
                session_meta,
                qr_text: None,
                delivery: None,
                notice: None,
            },
        );
        let evicted = d.model.push(id, now);
        for old_id in evicted {
            d.recycle_id(old_id);
        }
        d.qr.enqueue(id, qr_img);
    });
    sync_windows();
    wake_app();
    Ok(())
}

pub(super) fn apply_prefs(prefs: QuickAccessPrefs) {
    let had_evictions = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        if d.model.corner() != prefs.corner {
            d.clear_card_hover();
            d.hover_ear = false;
            d.model.set_hover_ear(false, now);
            d.press = None;
        }
        let evicted = d.model.apply_prefs(prefs, now);
        let any = !evicted.is_empty();
        for old_id in evicted {
            d.recycle_id(old_id);
        }
        any
    });
    sync_windows();
    if had_evictions {
        unsafe { wake_app() };
    }
}

pub(super) fn toast_position(
    work: RECT,
    dpi: u32,
    toast_w: i32,
    toast_h: i32,
    margin: i32,
) -> (i32, i32) {
    DOCK.with_borrow(|d| {
        d.model.toast_position(
            WorkArea {
                left: work.left,
                top: work.top,
                right: work.right,
                bottom: work.bottom,
            },
            dpi,
            toast_w,
            toast_h,
            margin,
        )
    })
}

#[path = "quick_access_present.rs"]
mod present;
pub(super) use present::{refresh_theme, sync_windows};

pub(super) fn saved_path(hwnd: HWND) -> Option<std::path::PathBuf> {
    DOCK.with_borrow(|d| d.cards.iter().find_map(|c| c.saved_path(hwnd)))
}

#[path = "quick_access_dock_events.rs"]
mod events;
pub(in crate::desktop) use events::{
    on_card_cancel_press, on_card_context_menu, on_card_down, on_card_leave, on_card_move,
    on_card_up, on_ear_click, on_ear_hover, on_stack_wheel,
};

#[path = "quick_access_delivery.rs"]
mod delivery;
pub(in crate::desktop) use delivery::{
    cancel_progress, dismiss_notice, finish_card, on_timer, poll_workers, start_copy_worker,
};

pub(super) fn take_actions() -> Vec<DockAction> {
    DOCK.with_borrow_mut(|d| d.actions.drain(..).collect())
}

pub(super) fn pop_recycle() -> Option<RecycleItem> {
    DOCK.with_borrow_mut(|d| d.recycles.pop_front())
}

pub(super) fn push_front_recycle(item: RecycleItem) {
    DOCK.with_borrow_mut(|d| d.recycles.push_front(item));
}

pub(super) unsafe fn shutdown() {
    let (mut cards, mut ear, mut tip, mut qr, mut copy, mut drag) = DOCK.with_borrow_mut(|d| {
        d.escape.release();
        let taken = std::mem::take(d);
        (
            taken.cards,
            taken.ear,
            taken.tip,
            taken.qr,
            taken.copy,
            taken.drag,
        )
    });
    qr.shutdown();
    copy.shutdown();
    drag.shutdown();
    tip.destroy();
    ear.destroy();
    for card in &mut cards {
        card.destroy();
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) use delivery::{
    test_card_ids, test_delivery_pending, test_expire_delivery, test_notice, test_snapshot,
};
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) use events::{card_menu, track_card_menu};

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) fn test_notice_language() -> impl Drop {
    use crate::ui_text::{current_language, set_language, DisplayLanguage};
    struct Restore(DisplayLanguage);
    impl Drop for Restore {
        fn drop(&mut self) {
            set_language(self.0);
        }
    }
    let guard = Restore(current_language());
    if std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR").is_some() {
        set_language(DisplayLanguage::SimplifiedChinese);
    }
    guard
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) fn test_print_notice(id: u64, name: &str) {
    DOCK.with_borrow(|d| {
        d.cards
            .iter()
            .find(|card| card.item_id == id)
            .unwrap()
            .print_notice(name)
    });
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(super) unsafe fn test_escape_hovered() {
    let hwnd = test_snapshot().0[0];
    let item = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u64;
    let hover = || {
        SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(LPARAM(0x00100010)));
        DOCK.with_borrow(|d| {
            assert_eq!(d.escape.owner, Some(hwnd));
            WPARAM(d.escape.generation as usize)
        })
    };
    let lp = LPARAM((VK_ESCAPE.0 as isize) << 16);
    let old = hover();
    on_card_leave(item);
    assert!(DOCK.with_borrow(|d| d.escape.owner.is_none()));
    let before_capture = hover();
    let capture = CaptureSuspendGuard::enter();
    assert!(DOCK.with_borrow(|d| d.escape.owner.is_none()));
    on_card_hotkey(hwnd, item, before_capture, lp, hwnd);
    drop(capture);
    let before_menu = hover();
    track_card_menu(hwnd, item, POINT::default(), |_, _, _| {
        SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(LPARAM(0x00100010)));
        assert!(DOCK.with_borrow(|d| d.menu_open && d.escape.owner.is_none()));
        on_card_hotkey(hwnd, item, before_menu, lp, hwnd);
        Ok(None)
    });
    let busy = hover();
    DOCK.with_borrow_mut(|d| d.drag.dragged_ids.push(item));
    on_card_hotkey(hwnd, item, busy, lp, hwnd);
    DOCK.with_borrow_mut(|d| d.drag.dragged_ids.clear());
    on_card_hotkey(hwnd, item, busy, lp, HWND::default());
    assert!(DOCK.with_borrow(|d| d.escape.owner.is_none()));
    let current = hover();
    on_card_hotkey(hwnd, item, old, lp, hwnd);
    assert_eq!(test_card_ids(), [item]);
    on_card_hotkey(hwnd, item, current, lp, hwnd);
    assert!(DOCK.with_borrow(|d| d.escape.owner.is_none()));
}
