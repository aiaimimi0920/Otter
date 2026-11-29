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
            let trail = self.trail.borrow();
            if trail.points().next().is_none() {
                return Ok(());
            }
            let brush = t.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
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
            Ok(())
        })?;
        c.present()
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
            WM_KEYDOWN if GetFocus() == h && wp.0 == usize::from(b'E') => {
                self.trail.borrow_mut().clear();
                self.paint(now)?;
                self.idle(h, now)?;
            }
            WM_LBUTTONUP => self.trail.borrow_mut().lift(),
            WM_LBUTTONDOWN | WM_MOUSEMOVE if GetFocus() == h => {
                let (x, y) = (lp.0 as i16, (lp.0 >> 16) as i16);
                let r = self.bounds;
                let mut t = self.trail.borrow_mut();
                if x < 0
                    || y < 0
                    || i32::from(x) >= r.right - r.left
                    || i32::from(y) >= r.bottom - r.top
                    || (msg == WM_MOUSEMOVE && wp.0 & 1 == 0)
                {
                    t.lift();
                    return Ok(1);
                }
                if msg == WM_LBUTTONDOWN {
                    t.begin(x, y, now)
                } else {
                    t.motion(x, y, now)
                }
                if t.points().next().is_some() {
                    self.idle_until.set(None);
                    self.arm(h, 16)?;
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
}
