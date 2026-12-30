//! Drag coordinates refer to mosaic pixels, not the possibly letterboxed preview.
use super::*;
use crate::long_capture::{trim::WorldRect, trim_snap::SnapIndex, ManualTrim, PanoramicMinimap};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON, VK_MENU,
};
#[path = "long_capture_trim_paint.rs"]
pub(super) mod paint;
const WATCH: usize = 0x4f69;
type Handle = [i8; 2]; // -1 near edge, +1 far edge, [0,0] translates the rectangle.
const HANDLES: [Handle; 8] = [
    [-1, -1],
    [1, -1],
    [1, 1],
    [-1, 1],
    [-1, 0],
    [0, -1],
    [1, 0],
    [0, 1],
];
fn center(r: RECT, [x, y]: Handle) -> POINT {
    let at = |a, b, v| match v {
        -1 => a,
        1 => b,
        _ => a + (b - a) / 2,
    };
    POINT {
        x: at(r.left, r.right, x),
        y: at(r.top, r.bottom, y),
    }
}
pub(super) fn contains(r: RECT, p: POINT) -> bool {
    (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
}
fn hit(stage: RECT, crop: RECT, p: POINT, dpi: u32, movable: bool) -> Option<Handle> {
    HANDLES
        .into_iter()
        .filter_map(|h| {
            let c = center(crop, h);
            if c.x < stage.left || c.y < stage.top || c.x > stage.right || c.y > stage.bottom {
                return None;
            }
            let dx = (p.x - c.x).abs();
            let dy = (p.y - c.y).abs();
            let radius = |v| px(if v == 0 { 10 } else { 6 }, dpi);
            (dx <= radius(h[0]) && dy <= radius(h[1])).then_some((dx + dy, h))
        })
        .min_by_key(|x| x.0)
        .map(|x| x.1)
        .or_else(|| (movable && contains(crop, p)).then_some([0, 0]))
}
#[derive(Clone, Copy)]
struct Drag {
    owner: HWND,
    handle: Handle,
    point: POINT,
    initial: ManualTrim,
    rect: WorldRect,
    scale: [f64; 2],
}
#[derive(Default)]
pub struct State {
    pub active: Cell<bool>,
    pub manual: Cell<ManualTrim>,
    pub stage: Cell<RECT>,
    pub flash: Cell<Option<i32>>,
    drag: Cell<Option<Drag>>,
    guides: Cell<Handle>,
    index: RefCell<SnapIndex>,
}
impl State {
    pub fn reindex(&self, mm: &PanoramicMinimap) {
        if self.active.get() {
            self.index.replace(SnapIndex::build(mm));
        }
    }
    pub fn end(&self, rollback: bool) -> bool {
        let Some(d) = self.drag.take() else {
            return false;
        };
        self.guides.set([0, 0]);
        if rollback {
            self.manual.set(d.initial);
        }
        // ReleaseCapture synchronously re-enters the window procedure.
        unsafe {
            let _ = KillTimer(Some(d.owner), WATCH);
            if GetCapture() == d.owner {
                let _ = ReleaseCapture();
            }
        }
        true
    }
    fn update(&self, input: &Input, p: POINT, dpi: u32, alt: bool) -> bool {
        let Some(d) = self.drag.get() else {
            return false;
        };
        let guard = input.recording.minimap.borrow();
        let Some(mm) = guard.as_ref() else {
            return false;
        };
        let prefs = input.recording.panoramic_prefs();
        let auto = mm.auto_world(prefs.crop_mode);
        let delta = [
            (f64::from(p.x - d.point.x) * d.scale[0]).round() as i64,
            (f64::from(p.y - d.point.y) * d.scale[1]).round() as i64,
        ];
        let mut guides = [0, 0];
        let mut result = d.initial;
        if d.handle == [0, 0] {
            result = d.initial.translate(auto, delta);
        } else if p != d.point {
            for axis in 0..2 {
                if d.handle[axis] == 0 || delta[axis] == 0 {
                    continue;
                }
                let far = d.handle[axis] > 0;
                let edge = |r: WorldRect| {
                    let (start, n) = if axis == 0 { (r.0, r.2) } else { (r.1, r.3) };
                    if far {
                        start + i64::from(n)
                    } else {
                        start
                    }
                };
                let at = edge(d.rect) + delta[axis];
                let snap = self.index.borrow().nearest(
                    axis,
                    at,
                    f64::from(px(8, dpi)) * d.scale[axis],
                    auto,
                    mm.active_viewport,
                    prefs.trim_auto_snap && !alt,
                );
                if let Some(s) = snap {
                    let mut snapped = result;
                    snapped.resize(auto, axis, far, (!s.release).then_some(s.at));
                    if edge(snapped.apply(auto)) == s.at {
                        result = snapped;
                        guides[axis] = d.handle[axis];
                        continue;
                    }
                }
                result.resize(auto, axis, far, Some(at));
            }
        }
        let changed = self.guides.replace(guides) != guides;
        self.manual.replace(result) != result || changed
    }
}
unsafe fn begin(hwnd: HWND, input: &Input, p: POINT, dpi: u32, double: bool) {
    let rec = &input.recording;
    let s = &rec.trim;
    if !GetCapture().is_invalid() || !rec.nav.viewport.get().is_some_and(|r| contains(r, p)) {
        return;
    }
    let initial = s.manual.get();
    let stage = s.stage.get();
    let Some((image, _, crop)) = sidecar_ui::geometry(stage, input) else {
        return;
    };
    let Some(handle) = hit(stage, crop, p, dpi, !initial.is_empty()) else {
        return;
    };
    let (auto, (w, h)) = {
        let guard = rec.minimap.borrow();
        let Some(mm) = guard.as_ref() else {
            return;
        };
        (
            mm.auto_world(rec.panoramic_prefs().crop_mode),
            mm.envelope_size,
        )
    };
    if double && handle.contains(&0) && handle != [0, 0] {
        let axis = usize::from(handle[0] == 0);
        let mut next = initial;
        next.resize(auto, axis, handle[axis] > 0, None);
        s.manual.set(next);
        refresh(hwnd);
        return;
    }
    rec.nav.pin(hwnd);
    SetCapture(hwnd);
    if GetCapture() != hwnd {
        return;
    }
    let scale = [
        f64::from(w) / f64::from((image.right - image.left).max(1)),
        f64::from(h) / f64::from((image.bottom - image.top).max(1)),
    ];
    s.drag.set(Some(Drag {
        owner: hwnd,
        handle,
        point: p,
        initial,
        rect: initial.apply(auto),
        scale,
    }));
    if SetTimer(Some(hwnd), WATCH, 32, None) == 0 {
        s.end(true);
    }
}
pub(super) unsafe fn message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    mut p: POINT,
    input: &Input,
) -> bool {
    let s = &input.recording.trim;
    if msg == WM_TIMER && wp.0 == sidecar_ui::FLASH {
        sidecar_ui::clear_flash(hwnd, input);
        return true;
    }
    if !s.active.get() {
        return false;
    }
    let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd).max(96);
    let enabled = || {
        !input.finish.pending()
            && !input.recording.finalized()
            && !crate::desktop::capture_input::finish_route::suspended(hwnd)
    };
    match msg {
        WM_SETCURSOR if wp.0 == hwnd.0 as usize => {
            if GetCursorPos(&mut p).is_err() || !ScreenToClient(hwnd, &mut p).as_bool() {
                return false;
            }
            let h = s.drag.get().map(|d| d.handle).or_else(|| {
                let stage = s.stage.get();
                let (_, _, crop) = sidecar_ui::geometry(stage, input)?;
                hit(stage, crop, p, dpi, !s.manual.get().is_empty())
            });
            let shape = match h {
                Some([0, 0]) => IDC_SIZEALL,
                Some([0, _]) => IDC_SIZENS,
                Some([_, 0]) => IDC_SIZEWE,
                Some([x, y]) if x == y => IDC_SIZENWSE,
                Some(_) => IDC_SIZENESW,
                None => IDC_ARROW,
            };
            if let Ok(cursor) = LoadCursorW(None, shape) {
                SetCursor(Some(cursor));
                SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1);
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            if enabled() {
                begin(hwnd, input, p, dpi, msg == WM_LBUTTONDBLCLK);
            }
        }
        WM_CANCELMODE | WM_CAPTURECHANGED | WM_KILLFOCUS if s.drag.get().is_some() => {
            s.end(true);
            refresh(hwnd);
        }
        WM_MOUSEMOVE | WM_LBUTTONUP | WM_TIMER
            if (msg != WM_TIMER || wp.0 == WATCH) && s.drag.get().is_some() =>
        {
            if !enabled()
                || GetCapture() != hwnd
                || (msg == WM_TIMER
                    && (GetCursorPos(&mut p).is_err() || !ScreenToClient(hwnd, &mut p).as_bool()))
            {
                s.end(true);
                refresh(hwnd);
                return true;
            }
            let done = if msg == WM_TIMER {
                GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0
            } else {
                msg == WM_LBUTTONUP || wp.0 & 1 == 0
            };
            let changed = s.update(input, p, dpi, GetAsyncKeyState(VK_MENU.0 as i32) < 0);
            if done {
                s.end(false);
            }
            if changed || done {
                refresh(hwnd);
            }
        }
        _ => return false,
    }
    true
}
