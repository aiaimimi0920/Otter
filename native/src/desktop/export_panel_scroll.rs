//! One scroll origin for left-hand HWNDs, their clipped parent tracks and the scrollbar.
//! Keep the controls as direct dialog children for GetDlgItem, IME and native Tab routing.
use super::{layout, modal_shell, Panel};
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

#[path = "export_panel_scroll_children.rs"]
mod children;
pub(super) use children::install;
#[path = "export_panel_scroll_input.rs"]
mod input;
pub(super) use input::{message, REFIT};

#[derive(Default)]
pub(super) struct Viewport {
    pub(super) cards: [[i32; 4]; 5],
    pub(super) footer_y: i32,
    dividers: [[i32; 3]; 2],
    rows: Vec<children::Row>,
    body: RECT,
    gutter: RECT,
    native_width: i32,
    line: i32,
    offset: i32,
    limit: i32,
    metrics: (u32, RECT, RECT),
    residual: i32,
    drag: Option<i32>,
    #[cfg(test)]
    presented: usize,
}

fn frame(anchor: RECT, work: RECT, dpi: u32, center: bool) -> RECT {
    let px = |n: i32| (n * dpi.max(96) as i32 + 48) / 96;
    let axis = |start: i32, end: i32, low: i32, high: i32, size: i32| {
        let size = px(size).min((high - low).max(1));
        let origin = if center {
            start + (end - start - size) / 2
        } else {
            start
        };
        let p = origin.clamp(low, (high - size).max(low));
        (p, p + size)
    };
    let (left, right) = axis(anchor.left, anchor.right, work.left, work.right, 704);
    let (top, bottom) = axis(anchor.top, anchor.bottom, work.top, work.bottom, 510);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

impl Viewport {
    unsafe fn measure(hwnd: HWND) -> Result<(u32, RECT, RECT)> {
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client)?;
        let mut base = RECT {
            right: 4,
            bottom: 8,
            ..Default::default()
        };
        MapDialogRect(hwnd, &mut base)?;
        Ok((GetDpiForWindow(hwnd), client, base))
    }

    pub(super) unsafe fn needs_refit(&self, hwnd: HWND) -> Result<bool> {
        Ok(self.metrics != Self::measure(hwnd)?)
    }

    /// Only opening the dialog or moving it to a different DPI may resize the frame.
    pub(super) unsafe fn resize(&mut self, hwnd: HWND, moved: Option<RECT>) -> Result<()> {
        let owner = GetWindow(hwnd, GW_OWNER)?;
        let mut anchor = RECT::default();
        GetWindowRect(owner, &mut anchor)?;
        let mut anchor = moved.unwrap_or(anchor);
        let work = crate::desktop::tool_panel::position::work_area(&anchor)?;
        if moved.is_none() && (!IsWindowVisible(owner).as_bool() || IsIconic(owner).as_bool()) {
            anchor = work;
        }
        let dpi = GetDpiForWindow(if moved.is_some() { hwnd } else { owner });
        let r = frame(anchor, work, dpi, moved.is_none());
        SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS,
        )?;

        self.metrics = Self::measure(hwnd)?;
        let (_, client, base) = self.metrics;
        self.line = base.bottom.max(1);
        self.native_width = (client.right * 4 + base.right / 2) / base.right.max(1);
        self.footer_y = (client.bottom * 8 / self.line - 28).max(78);
        layout::place_fixed(hwnd, self.footer_y);
        self.body = RECT {
            left: layout::column(client.right, 8),
            top: self.px(layout::BODY_TOP),
            right: layout::column(client.right, 218),
            bottom: self
                .px((self.footer_y - 2 * layout::BODY_GAP - layout::DEST_H)
                    .max(layout::BODY_TOP + 1)),
        };
        self.gutter = RECT {
            left: layout::column(client.right, 212),
            ..self.body
        };
        Ok(())
    }

    fn px(&self, dlu: i32) -> i32 {
        (dlu * self.line + 4) / 8
    }

    pub(super) unsafe fn content(&mut self, hwnd: HWND, geom: layout::CardLayout) -> Result<()> {
        self.cards = geom.cards;
        self.dividers = geom.dividers;
        // Parent cards use MapDialogRect while controls use the fixed client width.
        for r in self
            .cards
            .iter_mut()
            .map(|r| &mut r[..])
            .chain(self.dividers.iter_mut().map(|r| &mut r[..]))
        {
            let x = layout::column(self.native_width, r[0]);
            r[2] = layout::column(self.native_width, r[0] + r[2]) - x;
            r[0] = x;
        }
        self.limit = geom.max_scroll;
        let target = self.offset.min(self.limit);
        self.offset = 0;
        self.residual = 0;
        self.rows = children::capture(hwnd)?;
        self.place(target)
    }

    unsafe fn place(&mut self, next: i32) -> Result<()> {
        let delta = self.offset - next;
        for card in &mut self.cards[..3] {
            card[1] += delta;
        }
        for line in &mut self.dividers {
            line[1] += delta;
        }
        self.offset = next;
        let dy = self.px(next);
        children::place(&mut self.rows, self.body, dy)
    }

    /// WM_PRINT of the whole dialog includes the (potentially large) preview.
    /// Instead paint the background and only intersecting rows, in sibling order,
    /// into a DIB clipped by construction to the scrolling column.
    unsafe fn compose(&self, hwnd: HWND) -> Result<crate::software_dib::Bitmap> {
        use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
        let b = self.body;
        let frame = crate::software_dib::Bitmap::new(D2D_SIZE_U {
            width: (b.right - b.left) as u32,
            height: (b.bottom - b.top) as u32,
        })?;
        let dc = frame.dc();
        let saved = SaveDC(dc);
        if saved == 0 {
            return Err(E_FAIL.into());
        }
        SetViewportOrgEx(dc, -b.left, -b.top, None).ok()?;
        let wp = WPARAM(dc.0 as usize);
        modal_shell::paint_surface_with_footer(
            hwnd,
            dc,
            &self.cards[..3],
            &self.dividers,
            None,
            (modal_shell::BG_FOOTER, modal_shell::BORDER_CARD),
            Some(b),
        );
        self.paint_thumb(hwnd, dc);
        RestoreDC(dc, saved).ok()?;
        let dy = self.px(self.offset);
        for row in self.rows.iter().rev() {
            let r = row.bounds;
            if r.bottom - dy <= b.top || r.top - dy >= b.bottom {
                continue;
            }
            let saved = SaveDC(dc);
            if saved == 0 {
                return Err(E_FAIL.into());
            }
            SetViewportOrgEx(dc, r.left - b.left, r.top - dy - b.top, None).ok()?;
            if IntersectClipRect(dc, 0, 0, r.right - r.left, r.bottom - r.top) == RGN_ERROR {
                return Err(E_FAIL.into());
            }
            let flags = PRF_CLIENT | PRF_NONCLIENT | PRF_ERASEBKGND | PRF_CHILDREN;
            SendMessageW(row.hwnd, WM_PRINT, Some(wp), Some(LPARAM(flags as isize)));
            RestoreDC(dc, saved).ok()?;
        }
        Ok(frame)
    }

    unsafe fn present(&mut self, hwnd: HWND) -> bool {
        let Ok(frame) = self.compose(hwnd) else {
            return false;
        };
        // Use a client DC without WS_CLIPCHILDREN: the offscreen image already
        // contains the child pixels. Leave any pending preview/footer paint alone.
        let dc = GetDCEx(Some(hwnd), None, DCX_CACHE | DCX_CLIPSIBLINGS);
        if dc.is_invalid() {
            return false;
        }
        let b = self.body;
        let result = BitBlt(
            dc,
            b.left,
            b.top,
            b.right - b.left,
            b.bottom - b.top,
            Some(frame.dc()),
            0,
            0,
            SRCCOPY,
        );
        ReleaseDC(Some(hwnd), dc);
        if result.is_err() {
            return false;
        }
        #[cfg(test)]
        {
            self.presented += 1;
        }
        RedrawWindow(
            Some(hwnd),
            Some(&b),
            None,
            RDW_VALIDATE | RDW_ALLCHILDREN | RDW_NOERASE | RDW_NOFRAME,
        )
        .as_bool()
    }

    fn thumb(&self) -> RECT {
        let g = self.gutter;
        let h = g.bottom - g.top;
        let size = (h * h / (h + self.px(self.limit)).max(1))
            .max(self.px(14))
            .min(h);
        let top = g.top + (h - size) * self.offset / self.limit.max(1);
        let inset = (g.right - g.left) / 3;
        RECT {
            left: g.left + inset,
            right: g.right - inset,
            top,
            bottom: top + size,
        }
    }

    pub(super) unsafe fn paint(&self, hwnd: HWND, wp: WPARAM, colors: (u32, u32)) {
        let dc = HDC(wp.0 as _);
        let mut clip = RECT::default();
        if GetClientRect(hwnd, &mut clip).is_err() {
            return;
        }
        clip.top = self.body.top;
        clip.bottom = self.body.bottom;
        modal_shell::paint_surface_with_footer(
            hwnd,
            dc,
            &self.cards[..3],
            &self.dividers,
            Some(self.footer_y),
            colors,
            Some(clip),
        );
        let colors = modal_shell::theme(hwnd).map(|t| t.colors());
        for &[x, y, w, h] in &self.cards[3..] {
            let mut r = RECT {
                left: x,
                top: y,
                right: x + w,
                bottom: y + h,
            };
            if w > 0 && MapDialogRect(hwnd, &mut r).is_ok() {
                modal_shell::aa::rounded(
                    dc,
                    r,
                    modal_shell::px(hwnd, 6),
                    colors.map_or(modal_shell::BG_CARD, |c| c.panel),
                    colors.map_or(modal_shell::BORDER_CARD, |c| c.line),
                );
            }
        }
        self.paint_thumb(hwnd, dc);
    }

    unsafe fn paint_thumb(&self, hwnd: HWND, dc: HDC) {
        if self.limit > 0 {
            let color =
                modal_shell::theme(hwnd).map_or_else(modal_shell::text_muted, |t| t.colors().muted);
            let handle = self.thumb();
            modal_shell::aa::rounded(dc, handle, handle.right - handle.left, color, color);
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "export_panel_scroll_tests.rs"]
mod tests;
