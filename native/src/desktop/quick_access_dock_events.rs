//! Pointer, ear-toggle and wheel-scroll handlers for Quick Access.
use super::{
    input, monitor_work_and_dpi, sync_windows, wake_app, CardButton, CardHit, DockAction, Image,
    PressState, DOCK,
};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::ClientToScreen,
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_SHIFT},
        WindowsAndMessaging::{GetClientRect, GetForegroundWindow, IsWindow, SetForegroundWindow},
    },
};

// Present the tooltip last, after every card, notice and ear has settled its z-order.
pub(super) unsafe fn sync_tip(
    lay: &otter_core::quick_access_model::DockLayout,
    work: super::WorkArea,
    dpi: u32,
) {
    let (mut tip, target) = DOCK.with_borrow_mut(|d| {
        let target = if d.menu_open || d.drag.is_busy() {
            None
        } else if d.hover_ear {
            let key = if d.model.is_expanded() {
                "qa-tip-ear-collapse"
            } else {
                "qa-tip-ear-expand"
            };
            let r = lay.ear_rect;
            Some((
                key,
                RECT {
                    left: r.left,
                    top: r.top,
                    right: r.right,
                    bottom: r.bottom,
                },
            ))
        } else {
            d.hover_hit.and_then(|hit| {
                let slot = lay.cards.iter().find(|s| Some(s.id) == d.hover_card_id)?;
                let key = input::tooltip_key(hit, slot.locked)?;
                let r = slot.rect;
                let local = input::hit_rect(r.width(), r.height(), dpi, hit);
                Some((
                    key,
                    RECT {
                        left: r.left + local.left,
                        top: r.top + local.top,
                        right: r.left + local.right,
                        bottom: r.top + local.bottom,
                    },
                ))
            })
        };
        (std::mem::take(&mut d.tip), target)
    });
    match target {
        Some((key, anchor)) => tip.show(key, anchor, work, dpi),
        None => tip.hide(),
    }
    DOCK.with_borrow_mut(|d| d.tip = tip);
}

pub(in crate::desktop) unsafe fn on_ear_hover(hovered: bool) {
    let changed = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        let prev = d.hover_ear;
        if hovered {
            d.clear_card_hover();
        }
        d.hover_ear = hovered;
        d.model.set_hover_ear(hovered, now);
        prev != hovered
    });
    if changed {
        sync_windows();
    }
}

pub(in crate::desktop) unsafe fn on_ear_click() {
    let changed = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        d.clear_card_hover();
        d.model.toggle_ear(now)
    });
    if changed {
        sync_windows();
    }
}

pub(in crate::desktop) unsafe fn on_card_move(hwnd: HWND, item_id: u64, pt: POINT) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd).clamp(96, 768);
    let mut blocked = false;
    let (start_drag, changed) = DOCK.with_borrow_mut(|d| {
        if d.syncing || d.menu_open || d.drag.is_busy() || d.model.is_suspended() {
            return (None, false);
        }
        let now = d.now_ms();
        let has_qr = d
            .items
            .iter()
            .find(|i| i.id == item_id)
            .is_some_and(|i| i.qr_text.is_some());
        let hit = input::hit_test(rc.right - rc.left, rc.bottom - rc.top, dpi, pt, has_qr);
        let changed = d.hover_card_id != Some(item_id) || d.hover_hit != hit;
        d.hover_ear = false;
        d.model.set_hover_ear(false, now);
        // Hover changes visuals only. Esc belongs to the foreground app or the open menu.
        d.hover_card_id = Some(item_id);
        d.hover_hit = hit;
        d.model.set_hover_card(true, now);
        let mut drag_items = None;
        if let Some(press) = d.press.as_mut() {
            if !press.drag_started && press.item_id == item_id && press.hit == CardHit::Thumbnail {
                let dx = (pt.x - press.start.x).abs();
                let dy = (pt.y - press.start.y).abs();
                if dx >= 6 || dy >= 6 {
                    press.drag_started = true;
                    if d.protected {
                        blocked = true;
                        return (None, false);
                    }
                    d.model.set_dragging(true, now);
                    let selected = d.model.selected_ids();
                    let ids = if selected.len() >= 2 && selected.contains(&item_id) {
                        selected
                    } else {
                        vec![item_id]
                    };
                    let imgs: Vec<(u64, Image)> = ids
                        .into_iter()
                        .filter_map(|id| {
                            d.items
                                .iter()
                                .find(|it| it.id == id)
                                .map(|it| (id, it.image.clone()))
                        })
                        .collect();
                    drag_items = Some(imgs);
                }
            }
        }
        (drag_items, changed)
    });
    if blocked {
        super::finish_card(item_id, super::Receipt::ReviewRequired);
        return;
    }
    if let Some(imgs) = start_drag {
        let result = DOCK.with_borrow_mut(|d| {
            d.clear_card_hover();
            let result = d.drag.start(item_id, imgs);
            if result.is_err() {
                d.press = None;
                d.model.set_dragging(false, d.now_ms());
            }
            result
        });
        if let Err(reason) = result {
            super::finish_card(item_id, super::Receipt::Failed(reason));
        } else {
            sync_windows();
        }
        return;
    }
    if changed {
        sync_windows();
    }
}

pub(in crate::desktop) unsafe fn on_card_leave(item_id: u64) {
    let changed = DOCK.with_borrow_mut(|d| {
        if d.hover_card_id == Some(item_id) {
            d.clear_card_hover();
            true
        } else {
            false
        }
    });
    if changed {
        sync_windows();
    }
}

pub(in crate::desktop) unsafe fn on_card_down(hwnd: HWND, item_id: u64, pt: POINT) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() {
        return;
    }
    let dpi = GetDpiForWindow(hwnd).clamp(96, 768);
    DOCK.with_borrow_mut(|d| {
        let has_qr = d
            .items
            .iter()
            .find(|i| i.id == item_id)
            .is_some_and(|i| i.qr_text.is_some());
        if let Some(hit) = input::hit_test(rc.right - rc.left, rc.bottom - rc.top, dpi, pt, has_qr)
        {
            d.press = Some(PressState {
                item_id,
                hit,
                start: pt,
                drag_started: false,
            });
        }
    });
}

pub(in crate::desktop) unsafe fn on_card_cancel_press() {
    DOCK.with_borrow_mut(|d| {
        d.press = None;
    });
}

const CMD_VAULT: usize = 1;
const CMD_DELETE: usize = 2;
const CMD_BEAUTIFY: usize = 3;

pub(in crate::desktop) fn card_menu() -> Vec<crate::native_menu::Item> {
    [
        (CMD_BEAUTIFY, "pin-context-copy-beautified"),
        (CMD_VAULT, "pin-context-vault-export"),
        (CMD_DELETE, "qa-tip-delete"),
    ]
    .into_iter()
    .map(|(command, key)| crate::native_menu::Item {
        command,
        label: crate::ui_text::text(key).into(),
        enabled: true,
        checked: false,
        radio: false,
        default: false,
        separator: false,
        children: None,
        delete: None,
        preview: None,
        thumbnail: None,
        accent: None,
    })
    .collect()
}

pub(in crate::desktop) unsafe fn on_card_context_menu(hwnd: HWND, item_id: u64, point: POINT) {
    track_card_menu(
        hwnd,
        item_id,
        point,
        crate::native_menu::cascade::track_auto_width,
    );
}

pub(in crate::desktop) unsafe fn track_card_menu(
    hwnd: HWND,
    item_id: u64,
    mut screen: POINT,
    track: impl FnOnce(
        HWND,
        Vec<crate::native_menu::Item>,
        POINT,
    ) -> windows::core::Result<Option<usize>>,
) {
    if !ClientToScreen(hwnd, &mut screen).as_bool() {
        super::finish_card(item_id, super::Receipt::Failed("qa-notice-menu"));
        return;
    }
    if !DOCK.with_borrow_mut(|d| {
        if d.menu_open || !d.items.iter().any(|i| i.id == item_id) {
            return false;
        }
        d.menu_open = true;
        d.clear_card_hover();
        true
    }) {
        return;
    }
    sync_windows();
    // The themed cascade pumps messages: resolve the stable item again after it returns.
    let previous = GetForegroundWindow();
    let picked = track(hwnd, card_menu(), screen);
    // The cascade can activate its owner. Do not undo a user-initiated focus change.
    if previous != hwnd && GetForegroundWindow() == hwnd && IsWindow(Some(previous)).as_bool() {
        let _ = SetForegroundWindow(previous);
    }
    let wake = DOCK.with_borrow_mut(|d| {
        d.menu_open = false;
        d.model.reset_and_sync_timer(d.now_ms());
        let Some(item) = d.items.iter().find(|i| i.id == item_id) else {
            return false;
        };
        match picked.as_ref().ok().copied().flatten().unwrap_or(0) {
            CMD_BEAUTIFY => d.actions.push_back(DockAction::CopyImage {
                sequence: windows::Win32::System::DataExchange::GetClipboardSequenceNumber(),
                id: item.id,
                image: item.image.clone(),
                beautify: true,
            }),
            CMD_VAULT => d.actions.push_back(DockAction::VaultExport {
                id: item.id,
                image: item.image.clone(),
                origin: item.origin,
                unit: item.unit.clone(),
                meta: item.meta.clone(),
            }),
            CMD_DELETE => return dispatch_button(d, item_id, CardButton::Delete, false),
            _ => return false,
        }
        true
    });
    if let Err(err) = picked {
        eprintln!("native-qa-menu: {err}");
        super::finish_card(item_id, super::Receipt::Failed("qa-notice-menu"));
    }
    sync_windows();
    if wake {
        wake_app();
    }
}

pub(in crate::desktop) unsafe fn on_card_up(hwnd: HWND, item_id: u64, pt: POINT, _wp: WPARAM) {
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let dpi = GetDpiForWindow(hwnd).clamp(96, 768);
    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
    let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
    let wake = DOCK.with_borrow_mut(|d| {
        let now = d.now_ms();
        let Some(press) = d.press.take() else {
            return false;
        };
        if press.drag_started || press.item_id != item_id {
            return false;
        }
        let has_qr = d
            .items
            .iter()
            .find(|i| i.id == item_id)
            .is_some_and(|i| i.qr_text.is_some());
        if input::hit_test(rc.right - rc.left, rc.bottom - rc.top, dpi, pt, has_qr)
            != Some(press.hit)
        {
            return false;
        }
        match press.hit {
            CardHit::LockBadge => {
                d.model.toggle_lock(item_id, now);
                false
            }
            CardHit::QrBadge => {
                if let Some(text) = d
                    .items
                    .iter()
                    .find(|i| i.id == item_id)
                    .and_then(|i| i.qr_text.clone())
                {
                    d.actions
                        .push_back(DockAction::CopyQr { id: item_id, text });
                    return true;
                }
                false
            }
            CardHit::Thumbnail if ctrl => {
                d.model.toggle_select(item_id);
                false
            }
            CardHit::Thumbnail => {
                d.model.clear_selection();
                false
            }
            CardHit::Button(btn) => dispatch_button(d, item_id, btn, shift),
        }
    });
    sync_windows();
    if wake {
        wake_app();
    }
}

pub(super) fn dispatch_button(
    d: &mut super::DockState,
    item_id: u64,
    btn: CardButton,
    shift: bool,
) -> bool {
    match btn {
        CardButton::Pin | CardButton::PinEdit => {
            if let Some(item) = d.items.iter_mut().find(|i| i.id == item_id && !i.promoting) {
                // Keep the live card and its metadata until the host has actually adopted it.
                item.promoting = true;
                let edit = btn == CardButton::PinEdit;
                d.actions.push_back(DockAction::PromoteToPin {
                    id: item.id,
                    image: item.image.clone(),
                    origin: item.origin,
                    center: !edit && shift,
                    edit,
                    meta: item.meta.clone(),
                    session_meta: item.session_meta.clone(),
                });
                return true;
            }
            false
        }
        CardButton::Ocr => {
            if let Some(item) = d.items.iter().find(|i| i.id == item_id) {
                d.actions.push_back(DockAction::RunOcr {
                    id: item.id,
                    image: item.image.clone(),
                    origin: item.origin,
                });
                return true;
            }
            false
        }
        CardButton::Copy => {
            if let Some(item) = d.items.iter().find(|i| i.id == item_id) {
                d.actions.push_back(DockAction::CopyImage {
                    sequence: unsafe {
                        windows::Win32::System::DataExchange::GetClipboardSequenceNumber()
                    },
                    beautify: false,
                    id: item.id,
                    image: item.image.clone(),
                });
                return true;
            }
            false
        }
        CardButton::QuickSave => {
            if let Some(item) = d.items.iter().find(|i| i.id == item_id) {
                d.actions.push_back(DockAction::QuickSave {
                    id: item.id,
                    image: item.image.clone(),
                    origin: item.origin,
                });
                return true;
            }
            false
        }
        CardButton::Delete => {
            d.model.remove(item_id);
            d.recycle_id(item_id);
            true
        }
    }
}

pub(in crate::desktop) unsafe fn on_stack_wheel(delta: i32) {
    let steps = if delta > 0 {
        1
    } else if delta < 0 {
        -1
    } else {
        0
    };
    if steps == 0 {
        return;
    }
    let (work, dpi) = monitor_work_and_dpi(DOCK.with_borrow(|d| d.anchor));
    let changed = DOCK.with_borrow_mut(|d| {
        let slots = d.model.visible_slots_for(work, dpi);
        let changed = d.model.scroll_by(steps, slots);
        if changed {
            d.clear_card_hover();
        }
        changed
    });
    if changed {
        sync_windows();
    }
}
