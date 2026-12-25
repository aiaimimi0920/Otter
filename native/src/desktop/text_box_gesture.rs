//! Gesture-driven text creation (Scheme C): clicking places free unwrapped text, while dragging horizontally creates a wrapped text box at the dragged width.
use super::*;
#[path = "text_style_sample.rs"]
mod sample;
use crate::{desktop, editor::DocumentStamp, text_annotation::TextBox, viewport::Viewport};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    Graphics::Gdi::InvalidateRect,
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};

const DRAG_THRESHOLD_DIP: f32 = 8.0;
const MIN_BOX_WIDTH: f32 = 48.0;
const DEFAULT_BOX_PAD: f32 = 8.0;

pub(in crate::desktop) struct Drag {
    anchor_screen: Point,
    anchor_img: Point,
    cur_img: Point,
    extended: bool,
    sampling: bool,
    font_size: f32,
    stamp: DocumentStamp,
}

impl Drag {
    fn box_bounds(&self) -> (f32, f32, f32, f32) {
        let left = self.anchor_img.x.min(self.cur_img.x);
        let top = self.anchor_img.y.min(self.cur_img.y);
        if self.sampling {
            return (
                left,
                top,
                (self.cur_img.x - self.anchor_img.x).abs(),
                (self.cur_img.y - self.anchor_img.y).abs(),
            );
        }
        let width = (self.cur_img.x - self.anchor_img.x)
            .abs()
            .round()
            .clamp(MIN_BOX_WIDTH, 16384.0);
        let height = (self.cur_img.y - self.anchor_img.y)
            .abs()
            .max(self.font_size * 1.35 + DEFAULT_BOX_PAD * 2.0);
        (left, top, width, height)
    }

    pub(in crate::desktop) unsafe fn paint(
        &self,
        t: &ID2D1RenderTarget,
        b: &ID2D1SolidColorBrush,
        v: Viewport,
    ) {
        if !self.extended {
            return;
        }
        let (ix, iy, iw, ih) = self.box_bounds();
        let radius = if self.sampling { 0. } else { 6. * v.scale };
        let rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: v.origin.x + ix * v.scale,
                top: v.origin.y + iy * v.scale,
                right: v.origin.x + (ix + iw) * v.scale,
                bottom: v.origin.y + (iy + ih) * v.scale,
            },
            radiusX: radius,
            radiusY: radius,
        };
        let prev = b.GetColor();
        b.SetColor(&D2D1_COLOR_F {
            r: 0.85,
            g: 1.0,
            b: 0.22,
            a: 0.14,
        });
        t.FillRoundedRectangle(&rect, b);
        b.SetColor(&D2D1_COLOR_F {
            r: 0.85,
            g: 1.0,
            b: 0.22,
            a: 0.92,
        });
        t.DrawRoundedRectangle(&rect, b, 1.5, None);
        b.SetColor(&prev);
    }
}

pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    s: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    let esc = msg == WM_KEYDOWN && wp.0 == 27;
    if msg == WM_SETCURSOR
        && lp.0 as u16 == HTCLIENT as u16
        && s.canvas.try_borrow().is_ok_and(|c| c.text_sample_armed)
    {
        if let Ok(cursor) = LoadCursorW(None, IDC_CROSS) {
            SetCursor(Some(cursor));
            return true;
        }
    }
    if !matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_MOUSEMOVE
            | WM_LBUTTONUP
            | WM_CAPTURECHANGED
            | WM_CANCELMODE
            | WM_KILLFOCUS
    ) && !esc
    {
        return false;
    }

    if msg == WM_LBUTTONDOWN {
        let sampling = {
            let c = s.canvas.borrow();
            if c.tool != Tool::Text || c.tool_profiles.callout || c.crop_mode {
                return false;
            }
            c.text_sample_armed
        };
        let screen = desktop::procedure::logical_point(hwnd, lp);
        if !sampling && !desktop::display_edit::prepare_text_at(s, screen) {
            return true;
        }
        // Sampling an annotation must not select or begin editing it.
        let existing = if sampling {
            Ok(None)
        } else {
            let mut c = s.canvas.borrow_mut();
            c.cancel_gesture();
            Pending::at_point(&mut c, screen)
        };
        match existing {
            Ok(Some(pending)) => {
                run(hwnd, s, pending);
                return true;
            }
            Err(err) => {
                eprintln!("native-text-hit: {err}");
                return true;
            }
            Ok(None) => {}
        }
        {
            let mut c = s.canvas.borrow_mut();
            let Some(anchor_img) = c.image_point(screen, false) else {
                return true;
            };
            c.text_box_drag = Some(Drag {
                anchor_screen: screen,
                anchor_img,
                cur_img: anchor_img,
                extended: false,
                sampling,
                font_size: c.tool_profiles.text_font.font_size(),
                stamp: c.editor.document_stamp(),
            });
        }
        SetCapture(hwnd);
        if GetCapture() != hwnd {
            let mut c = s.canvas.borrow_mut();
            c.text_box_drag = None;
            c.text_sample_armed = false;
            drop(c);
            desktop::edit_properties::refresh(s);
        }
        return true;
    }

    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return false;
    };
    if c.text_box_drag.is_none() {
        if c.text_sample_armed && (esc || msg == WM_CANCELMODE) {
            c.text_sample_armed = false;
            drop(c);
            desktop::edit_properties::refresh(s);
            return esc;
        }
        return false;
    }

    if msg == WM_MOUSEMOVE {
        let screen = desktop::procedure::logical_point(hwnd, lp);
        let img = c.image_point(screen, true);
        if let Some(d) = c.text_box_drag.as_mut() {
            let dist = (screen.x - d.anchor_screen.x).hypot(screen.y - d.anchor_screen.y);
            if d.sampling || dist >= DRAG_THRESHOLD_DIP {
                d.extended = true;
            }
            if let Some(pt) = img {
                d.cur_img = pt;
            }
            if d.extended {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        return true;
    }

    let drag = c.text_box_drag.take();
    c.text_sample_armed = false;
    drop(c);
    let Some(mut drag) = drag else {
        return false;
    };
    let _ = InvalidateRect(Some(hwnd), None, false);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if drag.sampling {
        if msg == WM_LBUTTONUP {
            let screen = desktop::procedure::logical_point(hwnd, lp);
            sample::finish(hwnd, s, drag, screen);
        }
        desktop::edit_properties::refresh(s);
        return msg == WM_LBUTTONUP || esc;
    }
    if msg != WM_LBUTTONUP {
        return esc;
    }

    let pending = {
        let c = s.canvas.borrow();
        if !drag.stamp.matches(&c.editor) || c.tool != Tool::Text || c.tool_profiles.callout {
            return true;
        }
        let screen = desktop::procedure::logical_point(hwnd, lp);
        if (screen.x - drag.anchor_screen.x).hypot(screen.y - drag.anchor_screen.y)
            >= DRAG_THRESHOLD_DIP
        {
            drag.extended = true;
        }
        if let Some(end_img) = c.image_point(screen, true) {
            drag.cur_img = end_img;
        }
        let Some(image) = &c.image else {
            return true;
        };
        let mut style = c.editor.style();
        let (point, geometry) = if drag.extended {
            let (left, top, width, height) = drag.box_bounds();
            if style.fill().is_some() && style.corner_radius() == 0.0 {
                if let Some(rounded) = style.with_corner_radius(6.0) {
                    style = rounded;
                }
            }
            (
                Point { x: left, y: top },
                TextBox::new(width, DEFAULT_BOX_PAD).and_then(|b| b.with_min_height(height)),
            )
        } else {
            (drag.anchor_img, c.tool_profiles.text_box)
        };
        Pending {
            curve: Vec::new(),
            tip: None,
            leader_color: None,
            align_h: c.tool_profiles.text_align_h,
            align_v: c.tool_profiles.text_align_v,
            index: None,
            point,
            pixels: image.pixels.clone(),
            stamp: drag.stamp,
            text: None,
            geometry,
            tool: Tool::Text,
            font: c.tool_profiles.text_font.clone(),
            style,
        }
    };
    run(hwnd, s, pending);
    true
}
