//! Hit-test the actual painted canvas. Only the camera owns a drag inside the video;
//! clicking the content retargets a zoom, and dragging elsewhere moves the studio.
use super::*;
use otter_core::{
    record_auto_zoom::{preview_point_to_source_focus, CropRect},
    record_webcam_pip::PipPlacement,
};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
    Shell::{DefSubclassProc, RemoveWindowSubclass},
};

#[derive(Clone, Copy)]
pub(super) struct PreviewMap {
    pub(super) display: RECT,
    pub(super) canvas: [u32; 2],
    pub(super) pip: Option<PipPlacement>,
    crop: CropRect,
    source: [u32; 2],
    inner: [u32; 4],
    time: u32,
}

impl PreviewMap {
    pub(super) fn new(
        stage: RECT,
        frame: &render::PreviewFrame,
        source: [u32; 2],
        time: u32,
    ) -> Self {
        let canvas = [frame.image.width, frame.image.height];
        let display = crate::desktop::thumbnail_display::fitted_rect(stage, canvas);
        Self {
            display,
            canvas,
            source,
            time,
            pip: frame.pip,
            crop: frame.crop,
            inner: frame.inner,
        }
    }

    fn to_canvas(self, pt: POINT) -> [f32; 2] {
        let r = self.display;
        [
            (pt.x - r.left) as f32 * self.canvas[0] as f32 / (r.right - r.left).max(1) as f32,
            (pt.y - r.top) as f32 * self.canvas[1] as f32 / (r.bottom - r.top).max(1) as f32,
        ]
    }

    fn target(self, s: &State, pt: POINT) -> Option<Drag> {
        let [x, y] = self.to_canvas(pt);
        if let Some(pip) = self.pip.filter(|p| p.contains([x, y])) {
            return Some(Drag::Camera {
                map: self,
                original: s.pip_edit.get(),
                press: pt,
                rect: pip.rect,
            });
        }
        let [ix, iy, w, h] = self.inner;
        let u = (x - ix as f32) / w.max(1) as f32;
        let v = (y - iy as f32) / h.max(1) as f32;
        if !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
            return None;
        }
        let index = s
            .selected_zoom
            .get()
            .or_else(|| s.zoom.borrow().hit(self.time))?;
        let focus = preview_point_to_source_focus((u, v), self.crop, self.source);
        Some(Drag::Focus {
            press: pt,
            index,
            focus,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Camera {
        map: PreviewMap,
        original: PipEdit,
        press: POINT,
        rect: [i32; 4],
    },
    Focus {
        press: POINT,
        index: usize,
        focus: (f32, f32),
    },
}

fn point(lp: LPARAM) -> POINT {
    POINT {
        x: lp.0 as i16 as i32,
        y: (lp.0 >> 16) as i16 as i32,
    }
}

unsafe fn preview_target(pv: HWND, s: &State, mut screen: POINT) -> Option<Drag> {
    if !ScreenToClient(pv, &mut screen).as_bool() {
        return None;
    }
    s.preview_map.get()?.target(s, screen)
}

pub(super) unsafe fn is_drag_area(h: HWND, lp: LPARAM) -> bool {
    let mut pt = point(lp);
    if !ScreenToClient(h, &mut pt).as_bool() {
        return false;
    }
    // Never skip disabled children: disabled actions are still controls, not chrome.
    let child = ChildWindowFromPointEx(h, pt, CWP_ALL);
    if child == h {
        return true;
    }
    if child.is_invalid() {
        return false;
    }
    match GetDlgCtrlID(child) as u16 {
        modal_shell::TITLE_ID
        | layout::ID_METADATA
        | 38
        | 92
        | 31
        | 33
        | 35
        | 93
        | 86..=91
        | 40
        | 48
        | 49
        | ID_AUDIO_NOTE
        | beautify_ui::PIP_LABEL
        | beautify_ui::PIP_VALUE => true,
        30 => (GetWindowLongPtrW(h, USER) as *const State)
            .as_ref()
            .is_some_and(|s| preview_target(child, s, point(lp)).is_none()),
        _ => false,
    }
}

unsafe fn move_or_finish(pv: HWND, dialog: HWND, s: &State, pt: POINT, finish: bool) {
    let Some(drag) = s.preview_drag.get() else {
        return;
    };
    let moved =
        |p: POINT| pt.x.abs_diff(p.x).max(pt.y.abs_diff(p.y)) >= modal_shell::px(pv, 4) as u32;
    match drag {
        Drag::Camera {
            map,
            original,
            press,
            rect: [left, top, d, _],
        } => {
            let mut edit = original;
            if moved(press) {
                let [x, y] = map.to_canvas(pt);
                let [ax, ay] = map.to_canvas(press);
                let uv = |pos: f32, dim: u32| (pos / (dim as i32 - d).max(1) as f32).clamp(0., 1.);
                edit.anchor = Some((
                    uv(left as f32 + x - ax, map.canvas[0]),
                    uv(top as f32 + y - ay, map.canvas[1]),
                ));
            }
            s.pip_edit.set(edit);
            let _ = InvalidateRect(Some(pv), None, false);
        }
        Drag::Focus {
            press,
            index,
            focus,
        } => {
            if !finish && moved(press) {
                s.preview_drag.set(None);
                let _ = ReleaseCapture();
                let mut screen = pt;
                if ClientToScreen(pv, &mut screen).as_bool() {
                    let lp =
                        LPARAM((screen.x as u16 as isize) | ((screen.y as u16 as isize) << 16));
                    SendMessageW(
                        dialog,
                        WM_NCLBUTTONDOWN,
                        Some(WPARAM(HTCAPTION as usize)),
                        Some(lp),
                    );
                }
                return;
            }
            if finish && !moved(press) && s.zoom.borrow_mut().set_focus(index, focus.0, focus.1) {
                s.selected_zoom.set(Some(index));
            }
        }
    }
    if finish {
        s.preview_drag.set(None);
        let _ = ReleaseCapture();
        update(dialog, s);
    }
}

pub(super) unsafe extern "system" fn preview_proc(
    pv: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    raw: usize,
) -> LRESULT {
    let s = &*(raw as *const State);
    if msg == WM_NCDESTROY {
        s.preview_drag.set(None);
        let _ = RemoveWindowSubclass(pv, Some(preview_proc), id);
        return DefSubclassProc(pv, msg, wp, lp);
    }
    let Ok(dialog) = GetParent(pv) else {
        return DefSubclassProc(pv, msg, wp, lp);
    };
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT if s.ready.get() => {
            // Bypass STATIC's background fill before WM_DRAWITEM during playback.
            let mut paint = PAINTSTRUCT::default();
            let dc = BeginPaint(pv, &mut paint);
            let mut item = DRAWITEMSTRUCT {
                CtlID: 30,
                hwndItem: pv,
                hDC: dc,
                ..Default::default()
            };
            if !dc.is_invalid() && GetClientRect(pv, &mut item.rcItem).is_ok() {
                export_panel::paint_preview(dialog, s, &item);
            }
            let _ = EndPaint(pv, &paint);
            return LRESULT(0);
        }
        WM_NCHITTEST => {
            return LRESULT(if preview_target(pv, s, point(lp)).is_some() {
                HTCLIENT as isize
            } else {
                HTTRANSPARENT as isize
            });
        }
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok()
                && matches!(preview_target(pv, s, pt), Some(Drag::Camera { .. }))
            {
                if let Ok(cursor) = LoadCursorW(None, IDC_SIZEALL) {
                    SetCursor(Some(cursor));
                    return LRESULT(1);
                }
            }
        }
        WM_LBUTTONDOWN if GetCapture().is_invalid() => {
            if let Some(drag) = s.preview_map.get().and_then(|m| m.target(s, point(lp))) {
                player::stop_play(dialog, s);
                SetCapture(pv);
                if GetCapture() == pv {
                    s.preview_drag.set(Some(drag));
                }
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_LBUTTONUP if GetCapture() == pv => {
            move_or_finish(pv, dialog, s, point(lp), msg == WM_LBUTTONUP);
            return LRESULT(0);
        }
        WM_CANCELMODE | WM_CAPTURECHANGED => {
            if let Some(Drag::Camera { original, .. }) = s.preview_drag.take() {
                s.pip_edit.set(original);
                let _ = InvalidateRect(Some(pv), None, false);
            }
            if msg == WM_CANCELMODE && GetCapture() == pv {
                let _ = ReleaseCapture();
            }
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(pv, msg, wp, lp)
}
