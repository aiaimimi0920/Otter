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

// Receipts own transient feedback only. Never replay a receipt on another slot.
pub(in crate::desktop) fn finish_card(id: u64, receipt: Receipt) {
    let button = match &receipt {
        Receipt::Copied => Some(CardButton::Copy),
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

pub(in crate::desktop) fn dismiss_notice(hwnd: HWND) {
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
    });
    if cleared.is_some() {
        sync_windows();
    }
}

pub(in crate::desktop) unsafe fn poll_workers(owner: HWND, protected: bool) {
    let mut changed = false;
    let ready = DOCK.with_borrow_mut(|d| {
        if let Some((id, text)) = d.qr.poll() {
            if let Some(item) = d.items.iter_mut().find(|it| it.id == id) {
                item.qr_text = Some(text);
                changed = true;
            }
        }
        d.protected = protected;
        d.copy
            .poll()
            .filter(|(id, _, _)| d.items.iter().any(|it| it.id == *id))
    });
    // EmptyClipboard may synchronously notify a previous owner. Never hold the dock
    // borrow across that call or report success after losing the clipboard race.
    if let Some((id, sequence, payload)) = ready {
        let copied = !protected
            && payload.is_some_and(|payload| {
                matches!(
                    clipboard::copy_formats_checked(
                        owner,
                        &payload,
                        &[],
                        Some(sequence),
                        &mut None
                    ),
                    Ok(clipboard::Attempt::Finished(Some(_)))
                )
            });
        finish_card(
            id,
            if copied {
                Receipt::Copied
            } else {
                Receipt::CopyFailed
            },
        );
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
    if !DOCK.with_borrow_mut(|d| d.copy.start(id, sequence, image, style)) {
        finish_card(id, Receipt::CopyFailed);
    }
}

pub(in crate::desktop) unsafe fn on_timer() {
    if DOCK.with_borrow(|d| d.menu_open || d.model.is_suspended()) {
        return;
    }
    let ocr_busy = super::super::silent_ocr_job::is_busy();
    let mut need_sync = false;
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
    if let Some((ready, dibv5)) = ready_drag {
        let cancel = Arc::new(AtomicBool::new(false));
        if !DOCK.with_borrow(|d| d.protected) {
            // The drag offers a copy; neither completion nor cancellation consumes a card.
            let _ = super::super::drag_batch_prepare::run_ole_export_with_dibv5(
                ready,
                dibv5,
                cancel,
                |_| Ok(()),
            );
        }
        DOCK.with_borrow_mut(|d| {
            let now = d.now_ms();
            d.press = None;
            d.model.set_dragging(false, now);
            d.drag.dragged_ids.clear();
        });
        sync_windows();
        return;
    }
    DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        let wall = Instant::now();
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
