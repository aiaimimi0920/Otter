//! Wheel input and thumb capture apply only inside the parameter viewport.
use super::*;

pub(super) const REVEAL: u32 = WM_APP + 0x650;
pub(super) const PAGE: u32 = REVEAL + 1;
pub(super) const SPLIT_CHANGED: u32 = PAGE + 1;
pub(in super::super) const REFIT: u32 = SPLIT_CHANGED + 1;
impl Viewport {
    unsafe fn go(&mut self, hwnd: HWND, target: i32) -> Result<()> {
        let next = target.clamp(0, self.limit);
        if self.offset != next {
            #[cfg(test)]
            let started = std::time::Instant::now();
            self.place(next)?;
            // Publish a notch once, without chasing it through multiple timer frames.
            if !self.present(hwnd) {
                RedrawWindow(
                    Some(hwnd),
                    Some(&self.body),
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME | RDW_UPDATENOW,
                )
                .ok()?;
            }
            #[cfg(test)]
            if std::env::var_os("OTTER_NATIVE_SMOKE_TIMING").is_some() {
                eprintln!("scroll {:?}", started.elapsed());
            }
        }
        Ok(())
    }

    unsafe fn reveal(&mut self, hwnd: HWND, focus: HWND) -> Result<()> {
        let Some(row) = self.rows.iter().find(|r| r.hwnd == focus) else {
            return Ok(());
        };
        let y = self.px(self.offset);
        if let Some(step) = otter_interaction::export_panel::reveal_step(
            [row.bounds.top - y, row.bounds.bottom - y],
            [self.body.top, self.body.bottom],
            self.line,
            GetKeyState(VK_LBUTTON.0.into()) < 0,
        ) {
            self.go(hwnd, self.offset + step)?;
        }
        Ok(())
    }
}

pub(in super::super) unsafe fn message(
    hwnd: HWND,
    panel: &mut Panel,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> Result<bool> {
    let v = &mut panel.viewport;
    let mut pt = POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    };
    let page = (v.footer_y - layout::BODY_TOP - layout::BODY_GAP - 12).max(1);
    match msg {
        WM_DPICHANGED if panel.applied_flags.is_some() => {
            // Let DefDlgProc update its font and dialog base units first.
            PostMessageW(Some(hwnd), REFIT, WPARAM(0), LPARAM(0))?;
            return Ok(false);
        }
        REFIT => {
            let mut outer = RECT::default();
            GetWindowRect(hwnd, &mut outer)?;
            panel.applied_flags = None;
            v.resize(hwnd, Some(outer))?;
            super::super::sync_layout(hwnd, panel)?;
            if wp.0 == 0 {
                modal_shell::present_atomic(hwnd);
            }
        }
        SPLIT_CHANGED => super::super::status::sync_overwrite(hwnd, panel, false)?,
        REVEAL => v.reveal(hwnd, HWND(wp.0 as _))?,
        PAGE => v.go(hwnd, v.offset + if wp.0 == 0x21 { -page } else { page })?,
        WM_MOUSEWHEEL if v.limit > 0 => {
            if !ScreenToClient(hwnd, &mut pt).as_bool() || !PtInRect(&v.body, pt).as_bool() {
                return Ok(false);
            }
            let step = otter_interaction::export_panel::wheel(&mut v.residual, (wp.0 >> 16) as i16);
            v.go(hwnd, v.offset + step)?;
        }
        WM_LBUTTONDOWN if v.limit > 0 && PtInRect(&v.gutter, pt).as_bool() => {
            let thumb = v.thumb();
            if (thumb.top..thumb.bottom).contains(&pt.y) {
                v.drag = Some(pt.y - thumb.top);
                SetCapture(hwnd);
            } else {
                v.go(hwnd, v.offset + if pt.y < thumb.top { -page } else { page })?;
            }
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if v.drag.is_some() && GetCapture() == hwnd => {
            let thumb = v.thumb();
            let range = (v.gutter.bottom - v.gutter.top - thumb.bottom + thumb.top).max(1);
            let pos = pt.y - v.gutter.top - v.drag.unwrap();
            v.go(hwnd, ((pos * v.limit) + range / 2) / range)?;
            if msg == WM_LBUTTONUP {
                v.drag = None;
                let _ = ReleaseCapture();
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED if v.drag.take().is_some() => {
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}
