//! Local drawing and bounded interaction for the transparent laser surface.
use super::*;
impl Board {
    pub(super) unsafe fn idle(&self, h: HWND, now: u64) -> Result<()> {
        let deadline = MAX_MS.min(now.saturating_add(IDLE.into()));
        self.idle_until.set(Some(deadline));
        // Reset even when the period is unchanged (an explicit clear renews idle).
        if SetTimer(
            Some(h),
            TIMER,
            deadline.saturating_sub(now).max(1) as u32,
            None,
        ) == 0
        {
            return Err(Error::from_win32());
        }
        self.period.set(deadline.saturating_sub(now).max(1) as u32);
        Ok(())
    }
    pub(super) unsafe fn paint(&self, now: u64) -> Result<()> {
        let surface = self.surface.borrow();
        let c = surface.as_ref().ok_or_else(|| Error::from(E_ABORT))?;
        c.draw(|t| {
            t.Clear(Some(&D2D1_COLOR_F::default()));
            let brush = t.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            self.ink.borrow_mut().draw(t, &brush)?;
            let trail = self.trail.borrow();
            for (width, r, g, b, factor) in [(9., 1., 0.08, 0.02, 0.30), (3., 1., 0.84, 0.42, 1.)] {
                let mut last = None;
                for p in trail.points() {
                    let pt = D2D_POINT_2F {
                        x: p.x.into(),
                        y: p.y.into(),
                    };
                    brush.SetColor(&D2D1_COLOR_F {
                        r,
                        g,
                        b,
                        a: p.opacity(now) * factor,
                    });
                    if let Some(prev) = last.filter(|_| p.joined) {
                        t.DrawLine(prev, pt, &brush, width, None);
                    }
                    t.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: pt,
                            radiusX: width / 2.,
                            radiusY: width / 2.,
                        },
                        &brush,
                    );
                    last = Some(pt);
                }
            }
            if let Some(bar) = self.bar.borrow().as_ref() {
                bar.draw(
                    t,
                    &brush,
                    self.bounds.right - self.bounds.left,
                    self.bounds.bottom - self.bounds.top,
                    self.ink.borrow().action,
                );
                if let Some(region) = &self.region {
                    region.draw(t, &brush, bar, self.bounds);
                    region.stream.borrow().draw(t, &region.selection)?;
                }
            }
            Ok(())
        })?;
        c.present()?;
        if let Some(r) = &self.region {
            r.presented();
        }
        Ok(())
    }
    pub(super) unsafe fn event(
        &self,
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        now: u64,
    ) -> Result<isize> {
        if self.closed.get() {
            return Ok(0);
        }
        if now >= MAX_MS {
            self.end(h);
            return Ok(1);
        }
        match msg {
            WM_CLOSE | WM_CANCELMODE | WM_DISPLAYCHANGE | WM_DPICHANGED | WM_KILLFOCUS => {
                self.end(h)
            }
            WM_ACTIVATEAPP if wp.0 == 0 => self.end(h),
            WM_POWERBROADCAST if wp.0 == PBT_APMSUSPEND as usize => self.end(h),
            WM_COMMAND if wp.0 == IDCANCEL.0 as usize => self.end(h),
            WM_KEYDOWN if GetFocus() == h && wp.0 == 27 => self.end(h),
            _ if self.pass.get().is_some() => {
                let (saved, deadline) = self.pass.get().unwrap();
                if now >= deadline {
                    self.end(h);
                } else if msg == WM_KEYUP && wp.0 == 0x10 && GetFocus() == h {
                    saved.restore(h, &|| self.owns(h))?;
                    if self.owns(h) {
                        self.pass.take();
                        self.refresh(h)?;
                    }
                } else if msg == WM_NCHITTEST {
                    SetWindowLongPtrW(
                        h,
                        WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32),
                        HTTRANSPARENT as isize,
                    );
                } else if !matches!(msg, WM_MOUSEFIRST..=WM_MOUSELAST | WM_KEYFIRST..=WM_KEYLAST | WM_TIMER)
                {
                    return Ok(0);
                }
            }
            WM_KEYDOWN if GetFocus() == h => {
                if self.region.as_ref().is_some_and(|r| r.key(self, wp.0, lp)) {
                    self.refresh(h)?;
                    return Ok(1);
                }
                if wp.0 == 0x10 && lp.0 & (1 << 30) == 0 {
                    if self.region.is_some() {
                        return Ok(1);
                    } // Local privacy sheet never passes input through.
                    let styles =
                        crate::desktop::pin_click_through::Styles::snapshot(h, &|| self.owns(h))?;
                    self.trail.borrow_mut().clear();
                    self.ink.borrow_mut().editor.cancel();
                    self.paint(now)?;
                    self.pass.set(Some((styles, MAX_MS.min(now + 2000))));
                    self.arm(h, 2000.min((MAX_MS - now) as u32))?;
                    crate::desktop::pin_click_through::Styles::enable(h, &|| self.owns(h))?;
                } else if let Some(a) = toolbar::Bar::key(wp.0) {
                    self.select(h, a)?;
                } else {
                    return Ok(0);
                }
            }
            WM_LBUTTONUP | WM_LBUTTONDOWN | WM_MOUSEMOVE if GetFocus() == h => {
                self.pointer(h, msg, wp, lp, now)?
            }
            WM_TIMER if wp.0 == region::stream::TICK && self.region.is_some() => {
                let region = self.region.as_ref().unwrap();
                if !region.stream.borrow_mut().tick(self, now) {
                    self.end(h);
                } else if region.stream.borrow().changed() {
                    self.paint(now)?;
                }
            }
            WM_TIMER if wp.0 == TIMER => {
                if let Some(deadline) = self.idle_until.get() {
                    if now >= deadline {
                        self.end(h)
                    }
                } else {
                    let live = self.trail.borrow_mut().advance(now);
                    self.paint(now)?;
                    if !live {
                        self.idle(h, now)?;
                    }
                }
            }
            WM_ERASEBKGND => return Ok(1),
            _ => return Ok(0),
        }
        Ok(1)
    }
    unsafe fn owns(&self, h: HWND) -> bool {
        !self.closed.get() && GetWindowLongPtrW(h, USER) == self as *const _ as isize
    }
}
