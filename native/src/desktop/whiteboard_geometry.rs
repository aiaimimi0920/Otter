//! Isolated selector until a host owns a trustworthy live sheet identity.
//! No sampler or frame provider. Only the modal caller can take the result.
use super::*;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Target {
    pub display: u64,
    pub bounds: RECT,
    pub dpi: u32,
    pub generation: u64,
}
pub(super) struct Receipt {
    target: Target,
    region: RECT,
    issued: u64,
    expires: u64,
}
impl Receipt {
    pub(super) fn consume(self, current: Option<Target>, now: u64) -> Option<RECT> {
        (current == Some(self.target) && (self.issued..self.expires).contains(&now))
            .then_some(self.region)
    }
}
struct Selector<'a> {
    target: Target,
    current: &'a dyn Fn() -> Option<Target>,
    now: &'a dyn Fn() -> u64,
    until: u64,
    anchor: Cell<Option<(i32, i32)>>,
    outline: Cell<Option<RECT>>,
    released: Cell<bool>,
    painted: Cell<bool>,
    ended: Cell<bool>,
    receipt: Cell<Option<Receipt>>,
}
impl Selector<'_> {
    unsafe fn finish(&self, h: HWND, result: Option<Receipt>) {
        if !self.ended.replace(true) {
            self.receipt.set(result);
            let _ = KillTimer(Some(h), TIMER);
            let _ = EndDialog(h, 1);
        }
    }
    fn point(&self, lp: LPARAM) -> Option<(i32, i32)> {
        let r = self.target.bounds;
        let (x, y) = (i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16));
        (x >= 0 && y >= 0 && x < r.right - r.left && y < r.bottom - r.top).then_some((x, y))
    }
    unsafe fn paint(&self, h: HWND) {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(h, &mut ps);
        let mut client = RECT::default();
        let mut ok = !dc.is_invalid() && GetClientRect(h, &mut client).is_ok();
        if ok {
            ok = FillRect(dc, &client, HBRUSH(GetStockObject(BLACK_BRUSH).0)) != 0;
            if let Some(r) = self.outline.get() {
                ok &= FrameRect(dc, &r, HBRUSH(GetStockObject(WHITE_BRUSH).0)) != 0;
            }
        }
        let _ = EndPaint(h, &ps);
        self.painted
            .set(ok && self.released.get() && self.outline.get().is_some());
    }
}
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(h, USER, l.0);
    }
    let Some(s) = (GetWindowLongPtrW(h, USER) as *const Selector<'_>).as_ref() else {
        return 0;
    };
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(h, USER, 0);
        return 0;
    }
    if s.ended.get() {
        return 0;
    }
    if (s.current)() != Some(s.target) || (s.now)() >= s.until {
        s.finish(h, None);
        return 1;
    }
    let r = s.target.bounds;
    match msg {
        WM_INITDIALOG => {
            if SetWindowPos(
                h,
                None,
                0,
                0,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .is_err()
                || SetTimer(Some(h), TIMER, 100, None) == 0
            {
                s.finish(h, None);
            } else {
                let _ = SetFocus(Some(h));
            }
        }
        WM_PAINT => s.paint(h),
        WM_CLOSE | WM_CANCELMODE | WM_KILLFOCUS | WM_DPICHANGED | WM_DISPLAYCHANGE => {
            s.finish(h, None)
        }
        WM_ACTIVATEAPP if w.0 == 0 => s.finish(h, None),
        WM_COMMAND if w.0 == IDCANCEL.0 as usize => s.finish(h, None),
        WM_KEYDOWN if w.0 == 27 => s.finish(h, None),
        WM_POWERBROADCAST if w.0 == PBT_APMSUSPEND as usize => s.finish(h, None),
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE if GetFocus() == h => {
            if msg == WM_MOUSEMOVE && s.anchor.get().is_none() {
                return 0;
            }
            if msg == WM_MOUSEMOVE && w.0 & 1 == 0 {
                s.finish(h, None);
                return 1;
            }
            let Some(p) = s.point(l) else {
                s.finish(h, None);
                return 1;
            };
            if msg == WM_LBUTTONDOWN {
                s.anchor.set(Some(p));
                s.outline.set(None);
                s.released.set(false);
            } else if let Some(a) = s.anchor.get() {
                // Endpoints are pixels, output bounds are half-open. A click
                // without dragging does not silently choose a one-pixel tile.
                let region = RECT {
                    left: a.0.min(p.0),
                    top: a.1.min(p.1),
                    right: a.0.max(p.0) + 1,
                    bottom: a.1.max(p.1) + 1,
                };
                s.outline.set((a != p).then_some(region));
                if msg == WM_LBUTTONUP {
                    s.anchor.set(None);
                    s.released.set(true);
                }
            }
            s.painted.set(false);
            let _ = InvalidateRect(Some(h), None, false);
        }
        WM_KEYDOWN if w.0 == 13 && l.0 & (1 << 30) == 0 && GetFocus() == h && s.painted.get() => {
            if let Some(mut region) = s.outline.get() {
                let mut actual = RECT::default();
                // The opaque plane is a 1:1 diagram, not the source display:
                // never use its HWND's desktop position as image coordinates.
                if GetClientRect(h, &mut actual).is_err()
                    || actual.left != 0
                    || actual.top != 0
                    || actual.right != r.right - r.left
                    || actual.bottom != r.bottom - r.top
                {
                    s.finish(h, None);
                    return 1;
                }
                region.left += r.left;
                region.right += r.left;
                region.top += r.top;
                region.bottom += r.top;
                let issued = (s.now)();
                s.finish(
                    h,
                    Some(Receipt {
                        target: s.target,
                        region,
                        issued,
                        expires: s.until.min(issued.saturating_add(2000)),
                    }),
                );
            }
        }
        _ => return 0,
    }
    1
}
unsafe fn select(
    owner: HWND,
    t: Target,
    current: &dyn Fn() -> Option<Target>,
    now: &dyn Fn() -> u64,
    procedure: DLGPROC,
) -> Option<Receipt> {
    let r = t.bounds;
    if current() != Some(t)
        || t.display == 0
        || t.generation == 0
        || t.dpi == 0
        || !(1..=32767).contains(&r.right.checked_sub(r.left)?)
        || !(1..=32767).contains(&r.bottom.checked_sub(r.top)?)
    {
        return None;
    }
    let s = Selector {
        target: t,
        current,
        now,
        until: now().checked_add(15_000)?,
        anchor: Cell::new(None),
        outline: Cell::new(None),
        released: Cell::new(false),
        painted: Cell::new(false),
        ended: Cell::new(false),
        receipt: Cell::new(None),
    };
    let mut tpl = template();
    tpl[1] = WS_EX_TOOLWINDOW.0; // opaque drawing plane; no underlying imagery
    if DialogBoxIndirectParamW(
        None,
        tpl.as_ptr().cast(),
        Some(owner),
        procedure,
        LPARAM(&s as *const _ as isize),
    ) != 1
    {
        return None;
    }
    let receipt = s.receipt.take()?;
    (current() == Some(t) && now() < receipt.expires).then_some(receipt)
}
#[path = "whiteboard_geometry_tests.rs"]
pub(super) mod tests;
