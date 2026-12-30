//! Own asynchronous delivery outcomes and the dock's shared idle/feedback timer.
use super::{sync_windows, CardButton, Image, Receipt, DOCK};
use crate::desktop::{clipboard, export};
use otter_core::quick_access_model::TickOutcome;
use std::{
    sync::{atomic::AtomicBool, Arc},
    time::{Duration, Instant},
};
use windows::Win32::Foundation::HWND;

const DELIVERY_FLASH: Duration = Duration::from_millis(1200);
const NOTICE_TIME: Duration = Duration::from_millis(2800);

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "quick_access_failure_tests.rs"]
mod tests;

// Receipts own transient feedback only. Never replay a receipt on another slot.
pub(in crate::desktop) fn finish_card(id: u64, receipt: Receipt) {
    let button = match &receipt {
        Receipt::Copied | Receipt::TextCopied => Some(CardButton::Copy),
        Receipt::Saved(_) => Some(CardButton::QuickSave),
        _ => None,
    };
    let present = DOCK.with_borrow_mut(|d| {
        let Some(item) = d.items.iter_mut().find(|it| it.id == id) else {
            return false;
        };
        let now = Instant::now();
        let expires = (!receipt.pending()).then_some(now + NOTICE_TIME);
        let flash = if matches!(receipt, Receipt::Saved(_)) {
            NOTICE_TIME
        } else {
            DELIVERY_FLASH
        };
        item.delivery = button.map(|btn| (now + flash, btn));
        item.notice = Some((std::rc::Rc::new(receipt), expires));
        d.model.reset_and_sync_timer(d.now_ms());
        true
    });
    if present {
        sync_windows();
    }
}

pub(in crate::desktop) fn cancel_progress(
    id: u64,
    ticket: crate::desktop::silent_capture_job::Ticket,
) {
    let cleared = DOCK.with_borrow_mut(|d| {
        d.items
            .iter_mut()
            .find(|item| item.id == id)?
            .notice
            .take_if(|(r, _)| r.progress_ticket() == Some(ticket))
    });
    if cleared.is_some() {
        sync_windows();
    }
}

pub(in crate::desktop) fn dismiss_notice(hwnd: HWND) -> Option<u64> {
    let cleared = DOCK.with_borrow_mut(|d| {
        let id = d
            .cards
            .iter()
            .find(|c| c.notice_window() == Some(hwnd))?
            .item_id;
        d.items
            .iter_mut()
            .find(|item| item.id == id)?
            .notice
            .take_if(|(r, _)| !r.pending())
            .map(|_| id)
    });
    if cleared.is_some() {
        sync_windows();
    }
    cleared
}

// Host preparation can re-enter the message pump. Resolve the item by ID on both sides.
pub(in crate::desktop) fn promote(id: u64, prepare: impl FnOnce() -> windows::core::Result<()>) {
    if !DOCK.with_borrow(|d| d.items.iter().any(|item| item.id == id && item.promoting)) {
        return;
    }
    let result = prepare();
    DOCK.with_borrow_mut(|d| {
        if result.is_ok() {
            d.model.remove(id);
            d.take_item(id);
        } else if let Some(item) = d.items.iter_mut().find(|item| item.id == id) {
            item.promoting = false;
        }
    });
    if let Err(error) = result {
        eprintln!("native-qa-promote: {error}");
        finish_card(id, Receipt::Failed("qa-notice-pin"));
    } else {
        sync_windows();
    }
}

// Restore a refused hand-off without creating another history entry or evicting a newer item.
pub(in crate::desktop) fn recycle_failed(mut item: super::QuickAccessItem) -> bool {
    let id = item.id;
    let restored = DOCK.with_borrow_mut(|d| {
        if d.model.len() >= d.model.max_count() {
            return false;
        }
        let Some(image) = item.payload.image() else {
            return false;
        };
        item.thumb = super::build_thumbnail(image);
        d.qr.enqueue(id, image.clone());
        d.clear_card_hover();
        let evicted = d.model.push(id, d.now_ms());
        debug_assert!(evicted.is_empty());
        d.items.insert(0, item);
        true
    });
    if restored {
        finish_card(id, Receipt::Failed("qa-notice-recycle"));
    }
    restored
}

fn copy_receipt(result: windows::core::Result<clipboard::Attempt>) -> Receipt {
    match result {
        Ok(clipboard::Attempt::Finished(Some(_))) => Receipt::Copied,
        // A lost sequence race and an unverifiable post-close owner both return None.
        Ok(clipboard::Attempt::Finished(None)) => {
            Receipt::Failed("qa-notice-clipboard-unconfirmed")
        }
        Ok(clipboard::Attempt::Busy(_)) => Receipt::Failed("qa-notice-clipboard-busy"),
        Err(_) => Receipt::Failed("qa-notice-clipboard-write"),
    }
}

pub(in crate::desktop) unsafe fn poll_workers(owner: HWND, protected: bool) {
    let mut changed = false;
    let ready = DOCK.with_borrow_mut(|d| {
        let pending = d.qr.pending() || d.copy.pending();
        if let Some((id, text)) = d.qr.poll() {
            if let Some(item) = d.items.iter_mut().find(|it| it.id == id) {
                item.qr_text = Some(text);
                changed = true;
            }
        }
        d.protected = protected;
        let result = d
            .copy
            .poll()
            .filter(|(id, _, _)| d.items.iter().any(|it| it.id == *id));
        if pending && !d.qr.pending() && !d.copy.pending() {
            d.sync_timer();
        }
        result
    });
    // EmptyClipboard may synchronously notify a previous owner. Never hold the dock
    // borrow across that call or report success after losing the clipboard race.
    if let Some((id, sequence, payload)) = ready {
        let receipt = if protected {
            Receipt::ReviewRequired
        } else if let Some(payload) = payload {
            copy_receipt(clipboard::copy_formats_checked(
                owner,
                &payload,
                &[],
                Some(sequence),
                &mut None,
            ))
        } else {
            Receipt::Failed("qa-notice-encode")
        };
        finish_card(id, receipt);
        return;
    }
    if changed {
        sync_windows();
    }
}

pub(in crate::desktop) fn start_copy_worker(
    id: u64,
    sequence: u32,
    image: Image,
    style: Option<export::style::Snapshot>,
) {
    if let Err(reason) = DOCK.with_borrow_mut(|d| {
        d.copy.start(id, sequence, image, style)?;
        d.sync_timer();
        Ok(())
    }) {
        finish_card(id, Receipt::Failed(reason));
    }
}

pub(in crate::desktop) unsafe fn on_timer() {
    if DOCK.with_borrow(|d| d.menu_open || d.model.is_suspended()) {
        return;
    }
    let ocr_busy = super::super::silent_ocr_job::is_busy();
    // Query the foreground only once per dwell, outside the dock borrow. Explicit
    // clicks are independent of this gate and never require another click.
    let hover = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        d.model.consume_hover(now).then(|| d.policy.upgrade())
    });
    let mut need_sync = hover.is_some();
    if let Some(Some(policy)) = hover {
        let fullscreen = policy.try_borrow().ok().map(|p| p.fullscreen);
        if fullscreen
            .is_some_and(|f| !f.enabled || !crate::desktop::fullscreen_watch::matches(f.scope))
        {
            DOCK.with_borrow_mut(|d| {
                if d.hover_ear
                    && !d.model.is_suspended()
                    && !d.model.is_expanded()
                    && !d.drag.is_busy()
                    && !d.menu_open
                {
                    d.model.expand_hover(d.now_ms());
                }
            });
        }
    }
    let ready_drag = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        need_sync |= d.ocr_active != ocr_busy;
        d.model.set_ocr_busy(ocr_busy || d.has_progress(), now);
        let busy = d.drag.is_busy();
        let ready = d.drag.take_ready();
        if busy && !d.drag.is_busy() {
            d.model.set_dragging(false, now);
            need_sync = true;
        }
        ready
    });
    if let Some((id, result)) = ready_drag {
        // The drag offers a copy. Cancellation is not a failure and never consumes a card.
        let failure = match result {
            Err(reason) => Some(Receipt::Failed(reason)),
            Ok(_) if DOCK.with_borrow(|d| d.protected) => Some(Receipt::ReviewRequired),
            Ok((ready, dibv5)) => super::super::drag_batch_prepare::run_ole_export_with_dibv5(
                ready,
                dibv5,
                Arc::new(AtomicBool::new(false)),
                |_| Ok(()),
            )
            .err()
            .map(|_| Receipt::Failed("qa-notice-drag-drop")),
        };
        DOCK.with_borrow_mut(|d| {
            let now = d.now_ms();
            d.press = None;
            d.model.set_dragging(false, now);
            d.drag.dragged_ids.clear();
        });
        if let Some(receipt) = failure {
            finish_card(id, receipt);
        }
        sync_windows();
        return;
    }
    DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        let wall = Instant::now();
        need_sync |= d.pulse_until.take_if(|end| *end <= wall).is_some();
        for item in &mut d.items {
            need_sync |= item
                .notice
                .take_if(|(_, end)| end.is_some_and(|t| t <= wall))
                .is_some();
            need_sync |= item.delivery.take_if(|(end, _)| *end <= wall).is_some();
        }
        if !d.model.countdown_paused()
            && matches!(
                d.model.tick(now),
                TickOutcome::Folded | TickOutcome::Tick(_)
            )
        {
            need_sync = true;
        }
    });
    if need_sync {
        sync_windows();
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) fn test_expire_delivery(lock: Option<u64>) {
    DOCK.with_borrow_mut(|d| {
        if let Some(id) = lock {
            d.model.toggle_lock(id, d.now_ms());
        }
        for item in &mut d.items {
            if let Some((until, _)) = &mut item.delivery {
                *until = Instant::now();
            }
            if let Some((_, Some(until))) = &mut item.notice {
                *until = Instant::now();
            }
        }
    });
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) fn test_card_ids() -> Vec<u64> {
    DOCK.with_borrow(|d| d.items.iter().map(|item| item.id).collect())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) fn test_delivery_pending(id: u64) -> bool {
    DOCK.with_borrow(|d| {
        d.items
            .iter()
            .find(|it| it.id == id)
            .unwrap()
            .delivery
            .is_some()
    })
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) fn test_notice(id: u64) -> Option<HWND> {
    DOCK.with_borrow(|d| d.cards.iter().find(|c| c.item_id == id)?.notice_window())
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) fn test_snapshot() -> (Vec<HWND>, HWND, bool, bool, usize, usize) {
    DOCK.with_borrow(|d| {
        let card_hwnds = d
            .cards
            .iter()
            .take(d.model.len())
            .map(|c| c.hwnd)
            .filter(|h| !h.is_invalid())
            .collect();
        (
            card_hwnds,
            d.ear.hwnd,
            d.model.is_expanded(),
            d.model.is_suspended(),
            d.model.len(),
            d.recycles.len(),
        )
    })
}
