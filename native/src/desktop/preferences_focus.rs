//! Keyboard order for the two editable Preferences pages and their Graphite
//! sheets. Native EDITs keep the caret; painted controls focus their owner.
use super::{
    preferences_beautify_modal_layout::{MHit, MLayout},
    preferences_geometry::compute_layout,
    preferences_layout::{Hit, Layout, Page, PrefsState},
    preferences_theme::{focus_color, px, pxf, stroke_rr},
    preferences_watermark_modal_layout::{WHit, WLayout, WSlot},
    preferences_window::WindowHost,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Direct2D::ID2D1DCRenderTarget;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, IsChild, IsWindow, IsWindowVisible, MSG, WM_KEYDOWN,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop<H> {
    Edit(usize),
    Button(H),
}

pub(super) struct Order<H>(Vec<(Stop<H>, RECT)>);

impl<H: Copy + Eq> Order<H> {
    fn new(
        buttons: &[(H, RECT)],
        enabled: impl Fn(H) -> bool,
        edits: impl Iterator<Item = (usize, RECT)>,
    ) -> Self {
        let mut stops: Vec<_> = buttons
            .iter()
            .filter(|(hit, _)| enabled(*hit))
            .map(|&(hit, rc)| (Stop::Button(hit), rc))
            .chain(edits.map(|(slot, rc)| (Stop::Edit(slot), rc)))
            .collect();
        // A row may have controls of different heights. Group overlapping
        // vertical spans before going left to right, even at fractional DPI.
        stops.sort_by_key(|(_, rc)| rc.top);
        let mut rest = stops.as_mut_slice();
        while let Some((_, first)) = rest.first() {
            let count = rest.partition_point(|(_, rc)| rc.top < first.bottom);
            let (row, next) = rest.split_at_mut(count.max(1));
            row.sort_by_key(|(_, rc)| rc.left);
            rest = next;
        }
        Self(stops)
    }

    fn next(&self, current: Option<Stop<H>>, reverse: bool) -> Option<(Stop<H>, RECT)> {
        let n = self.0.len();
        let index = match self.0.iter().position(|&(stop, _)| Some(stop) == current) {
            Some(i) if reverse => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if reverse => n.checked_sub(1)?,
            None => self
                .0
                .iter()
                .position(|(s, _)| matches!(s, Stop::Edit(_)))
                .unwrap_or(0),
        };
        self.0.get(index).copied()
    }

    fn target(&self, key: Key<H>) -> Option<(Stop<H>, RECT)> {
        match key {
            Key::Tab(current, reverse) => self.next(current, reverse),
            Key::Press(hit) => self
                .0
                .iter()
                .copied()
                .find(|(s, _)| *s == Stop::Button(hit)),
        }
    }
}

pub(super) fn beautify(layout: &MLayout) -> Order<MHit> {
    Order::new(
        &layout.hits,
        |_| true,
        layout
            .edit_boxes
            .iter()
            .map(|&(slot, rc, _)| (slot as usize, rc)),
    )
}

pub(super) fn watermark(layout: &WLayout, lsb: bool, busy: bool, can_copy: bool) -> Order<WHit> {
    Order::new(
        &layout.hits,
        |hit| match hit {
            WHit::InvStr(_) => !lsb,
            WHit::DetFile | WHit::DetClip => !busy,
            WHit::DetCopy => can_copy,
            _ => true,
        },
        layout
            .edits
            .iter()
            .filter(|e| !busy || e.slot != WSlot::DetKey)
            .map(|e| (e.slot as usize, e.box_rc)),
    )
}

#[derive(Clone, Copy)]
enum Key<H> {
    Tab(Option<Stop<H>>, bool),
    Press(H),
}

unsafe fn key<H: Copy>(
    owner: HWND,
    msg: &MSG,
    focused: Option<H>,
    edits: &[HWND],
) -> Option<Key<H>> {
    let vk = msg.wParam.0 as u16;
    if vk == VK_TAB.0 && GetKeyState(VK_CONTROL.0 as i32) >= 0 {
        let current = if msg.hwnd == owner {
            focused.map(Stop::Button)
        } else {
            edits.iter().position(|&e| e == msg.hwnd).map(Stop::Edit)
        };
        return Some(Key::Tab(current, GetKeyState(VK_SHIFT.0 as i32) < 0));
    }
    if msg.hwnd == owner && (vk == VK_SPACE.0 || vk == VK_RETURN.0) {
        return focused.map(Key::Press);
    }
    None
}

unsafe fn focus<H>(owner: HWND, edits: &[HWND], target: Stop<H>) -> Option<H> {
    let (hwnd, button) = match target {
        Stop::Edit(i) => (edits[i], None),
        Stop::Button(hit) => (owner, Some(hit)),
    };
    if IsWindowVisible(hwnd).as_bool() && IsWindowEnabled(hwnd).as_bool() {
        let _ = SetFocus(Some(hwnd));
    }
    let _ = InvalidateRect(Some(owner), None, false);
    button.filter(|_| GetFocus() == owner)
}

pub(super) enum SheetKey<H> {
    Pass,
    Focus(Option<H>),
    Invoke(H),
}

// A disabled/disappeared target never falls through to the default Enter action.
pub(super) unsafe fn sheet_key<H: Copy + Eq>(
    owner: HWND,
    msg: &MSG,
    focused: Option<H>,
    edits: &[HWND],
    done: bool,
    (confirm, cancel): (H, H),
    order: impl FnOnce(RECT) -> Order<H>,
) -> SheetKey<H> {
    if msg.message != WM_KEYDOWN
        || !IsWindow(Some(owner)).as_bool()
        || (msg.hwnd != owner && !IsChild(owner, msg.hwnd).as_bool())
    {
        return SheetKey::Pass;
    }
    if done || !IsWindowEnabled(owner).as_bool() {
        return SheetKey::Focus(focused);
    }
    let Some(key) = key(owner, msg, focused, edits) else {
        return match VIRTUAL_KEY(msg.wParam.0 as u16) {
            VK_ESCAPE => SheetKey::Invoke(cancel),
            VK_RETURN => SheetKey::Invoke(confirm),
            _ => SheetKey::Pass,
        };
    };
    let mut client = RECT::default();
    let _ = GetClientRect(owner, &mut client);
    match (key, order(client).target(key)) {
        (Key::Tab(..), Some((stop, _))) => SheetKey::Focus(focus(owner, edits, stop)),
        (Key::Press(hit), Some(_)) => SheetKey::Invoke(hit),
        _ => SheetKey::Focus(None),
    }
}

fn page_order(lay: &Layout) -> Order<Hit> {
    Order::new(
        &lay.hits,
        |hit| hit != Hit::Scrollbar,
        lay.edits.iter().map(|e| (e.slot as usize, e.box_rc)),
    )
}

fn page_target(
    state: &PrefsState,
    mut client: RECT,
    dpi: u32,
    key: Key<Hit>,
) -> Option<(Stop<Hit>, i32)> {
    let lay = compute_layout(state, client, dpi);
    if state.page == Page::Network && lay.edits.is_empty() && matches!(key, Key::Tab(None, false)) {
        return Some((Stop::Button(Hit::NetModeSelect), 0));
    }
    let Some((_, _, max)) = lay.scroll_thumb else {
        return page_order(&lay).target(key).map(|(stop, _)| (stop, 0));
    };
    // apply_sheet_scroll culls fully hidden buttons. Lay out the complete
    // body once for Tab order, then reveal only the requested field/row.
    client.bottom += max;
    let full = compute_layout(state, client, dpi);
    let (stop, rc) = page_order(&full).target(key)?;
    let mut scroll = state.scroll.clamp(0, max);
    if !matches!(
        stop,
        Stop::Button(Hit::Tab(_) | Hit::Close | Hit::Cancel | Hit::Apply)
    ) {
        let pad = px(dpi, 4);
        let top = rc.top - lay.sheet.top - pad;
        let bottom = rc.bottom - lay.sheet.bottom + pad;
        scroll = scroll.min(top).max(bottom).clamp(0, max);
    }
    Some((stop, scroll))
}

impl WindowHost {
    pub(super) unsafe fn focus_key(&mut self, hwnd: HWND, msg: &MSG) -> bool {
        let page = self.state.page;
        if !matches!(page, Page::Network | Page::Naming) {
            return false;
        }
        let Some(key) = key(hwnd, msg, self.key_hit, &self.edits) else {
            return false;
        };
        self.stop_scroll(hwnd);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let Some((target, scroll)) = page_target(&self.state, client, self.dpi, key) else {
            self.key_hit = None;
            return true;
        };
        if self.state.scroll != scroll {
            self.state.scroll = scroll;
            self.sync_edits(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        match key {
            Key::Tab(..) => self.key_hit = focus(hwnd, &self.edits, target),
            Key::Press(hit) => {
                if let Some(anchor) = compute_layout(&self.state, client, self.dpi).rect_of(hit) {
                    self.handle_hit(hwnd, hit, anchor);
                    if self.state.page != page {
                        self.key_hit = None;
                    }
                }
            }
        }
        true
    }
}

pub(super) unsafe fn paint_ring(rt: &ID2D1DCRenderTarget, mut rc: RECT, dpi: u32) {
    let pad = px(dpi, 2);
    rc.left -= pad;
    rc.right += pad;
    rc.top -= pad;
    rc.bottom += pad;
    stroke_rr(rt, rc, pxf(dpi, 7.0), focus_color(), pxf(dpi, 1.5));
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_focus_tests.rs"]
mod tests;
