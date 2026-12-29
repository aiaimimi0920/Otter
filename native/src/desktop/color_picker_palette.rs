//! One roving grid cell for keyboard and pointer input, including the trailing Add cell.
use super::{child, sync_inputs, Data, Layout, ID_PALETTE};
use crate::desktop::color_dialog::{
    layout::{dip, COLUMNS},
    value::same_swatch,
};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{InvalidateRect, ScreenToClient},
    UI::Input::KeyboardAndMouse::*,
};

fn hit(d: &Data, p: POINT) -> Option<(usize, bool)> {
    let colors = d.palette.borrow();
    let (index, badge) = d.layout.swatch_at(colors.len(), d.scroll.get(), p)?;
    Some((index, badge && colors.get(index).is_some_and(|c| c.a != 0)))
}

pub(in crate::desktop::color_dialog) unsafe fn hover(hwnd: HWND, d: &Data, pt: Option<POINT>) {
    let hit = pt.and_then(|mut p| {
        ScreenToClient(hwnd, &mut p).as_bool().then_some(())?;
        hit(
            d,
            POINT {
                x: dip(p.x, d.layout.dpi),
                y: dip(p.y, d.layout.dpi),
            },
        )
    });
    let index = hit.map(|(i, _)| i);
    let badge = hit.is_some_and(|(_, del)| del);
    let old = (d.hot_swatch.replace(index), d.hot_remove.replace(badge));
    if old != (index, badge) {
        let _ = InvalidateRect(Some(child(hwnd, ID_PALETTE)), None, false);
    }
}

fn select(d: &Data, mut index: usize, activate: bool) {
    let mut colors = d.palette.borrow_mut();
    if let Some(c) = colors.get(index) {
        let mut v = d.value.get();
        v.load_rgba(*c, d.layout.allow_alpha);
        d.value.set(v);
    } else if activate {
        let cur = d.value.get().rgba(d.layout.allow_alpha);
        if let Some(existing) = colors.iter().position(|c| same_swatch(*c, cur)) {
            index = existing;
        } else if colors.len() < 4096 {
            colors.push(cur);
        }
    }
    d.selected.set(Some(index));
    d.scroll.set(d.layout.reveal(index, d.scroll.get()));
}

fn remove(d: &Data, index: usize) {
    let mut colors = d.palette.borrow_mut();
    if colors.get(index).is_none_or(|c| c.a == 0) {
        return; // Neither transparency nor Add is deletable.
    }
    let removed = colors.remove(index);
    let mut rem = d.removed.borrow_mut();
    if rem.len() < 4096 && !rem.iter().any(|c| same_swatch(*c, removed)) {
        rem.push(removed);
    }
    d.selected.set(None);
    d.hot_swatch.set(None);
    d.hot_remove.set(false);
    d.scroll
        .set(d.scroll.get().min(Layout::max_scroll(colors.len())));
}

pub(in crate::desktop::color_dialog) unsafe fn click(hwnd: HWND, d: &Data, p: POINT, right: bool) {
    let Some((index, badge)) = hit(d, p) else {
        return;
    };
    // Leave the EDIT before syncing: it preserves the focused field's typed draft.
    let _ = SetFocus(Some(child(hwnd, ID_PALETTE)));
    if right || (badge && d.hot_swatch.get() == Some(index)) {
        remove(d, index);
    } else {
        select(d, index, true);
    }
    sync_inputs(hwnd, d);
}

pub(in crate::desktop::color_dialog) fn cursor(d: &Data) -> usize {
    d.selected
        .get()
        .unwrap_or_else(|| Layout::first_row(d.scroll.get()))
}

/// Consume arrows before IsDialogMessage can transfer focus to another BUTTON.
/// Horizontal moves wrap across rows. A short last row still exposes Add.
pub(in crate::desktop::color_dialog) unsafe fn key(hwnd: HWND, d: &Data, vk: VIRTUAL_KEY) -> bool {
    let last = d.palette.borrow().len();
    let i = cursor(d);
    let next = match vk {
        VK_LEFT => {
            if i == 0 {
                last
            } else {
                i - 1
            }
        }
        VK_RIGHT => {
            if i == last {
                0
            } else {
                i + 1
            }
        }
        VK_UP => {
            if i < COLUMNS {
                (last / COLUMNS * COLUMNS + i).min(last)
            } else {
                i - COLUMNS
            }
        }
        VK_DOWN => {
            if i / COLUMNS == last / COLUMNS {
                i % COLUMNS
            } else {
                (i + COLUMNS).min(last)
            }
        }
        VK_HOME => 0,
        VK_END => last,
        VK_SPACE => i,
        VK_RETURN if i == last => i,
        VK_DELETE => {
            if let Some(selected) = d.selected.get() {
                remove(d, selected);
                sync_inputs(hwnd, d);
            }
            return true;
        }
        _ => return false,
    };
    d.hot_swatch.set(None);
    d.hot_remove.set(false);
    select(d, next, matches!(vk, VK_SPACE | VK_RETURN));
    sync_inputs(hwnd, d);
    true
}
