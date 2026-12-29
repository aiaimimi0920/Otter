//! Session-local preview sizing and slider capture. Zoom never submits a
//! wheel, changes the selection or changes the worker's export preferences.
use super::*;
use otter_core::long_capture::panoramic_compose::PreviewZoom;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON,
};

const TIMER_ZOOM: usize = 0x4f67;
#[path = "long_capture_zoom_controls.rs"]
mod controls;
use controls::Hit;

// The worker sends a disposable, binary-alpha display layer. Matte holes once
// on receipt, never copy the large image on paint or alter coverage evidence.
pub(in crate::desktop::capture_input::long_capture_dialog) fn accept(
    input: &Input,
    mut map: crate::long_capture::PanoramicMinimap,
) {
    use otter_core::wave3_prefs::PanoramicCropMode;
    if input.finish.pending() {
        map.detail = None;
    }
    let bg = (map.detail.is_some()
        && input.recording.panoramic_prefs().crop_mode
            == PanoramicCropMode::FullEnvelopeBackgroundFill)
        .then(|| map.sampled_background());
    if let Some(detail) = map.detail.as_mut() {
        let width = detail.window.size[0] as usize;
        if let Some(bytes) = detail.pixels.as_mut_unique() {
            for (i, p) in bytes.chunks_exact_mut(4).enumerate() {
                if p[3] == 0 {
                    let color = bg.unwrap_or_else(|| {
                        if ((i % width) / 8 + (i / width) / 8).is_multiple_of(2) {
                            [0x24, 0x1c, 0x18]
                        } else {
                            [0x31, 0x26, 0x20]
                        }
                    });
                    p[..3].copy_from_slice(&color);
                    p[3] = 255;
                }
            }
        } else {
            map.detail = None;
        }
    }
    input.recording.minimap.replace(Some(map));
}

pub(super) fn placement(
    region: Region,
    screen: RECT,
    dpi: u32,
    image: (u32, u32),
    panoramic: bool,
) -> RECT {
    let gap = px(12, dpi);
    let right = screen.right - (region.left + region.width) - gap * 2;
    let left = region.left - screen.left - gap * 2;
    let available = screen.right - screen.left - gap * 2;
    let width = px(240, dpi).min(available).max(1);
    let extra = if panoramic { px(28, dpi) } else { 0 };
    let max_height = (px(640, dpi) + extra)
        .min(screen.bottom - screen.top - gap * 2)
        .max(1);
    let image_height = (u64::from(image.1) * width.saturating_sub(px(40, dpi)).max(1) as u64
        / u64::from(image.0.max(1))) as i64;
    let height = (image_height + i64::from(px(116, dpi) + extra))
        .max(i64::from(px(192, dpi) + extra))
        .min(i64::from(max_height)) as i32;
    let x = if right >= width {
        region.left + region.width + gap
    } else if left >= width {
        region.left - gap - width
    } else {
        screen.right - gap - width
    };
    let y = region.top.clamp(
        screen.top + gap,
        (screen.bottom - gap - height).max(screen.top + gap),
    );
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

#[derive(Clone, Copy)]
struct Drag {
    hwnd: HWND,
    top: i32,
    range: (i32, i32),
    fit: u32,
    envelope: (u32, u32),
}

#[derive(Default)]
pub struct State {
    strip: Cell<RECT>,
    dpi: Cell<u32>,
    fit: Cell<u32>,
    percent: Cell<u32>, // zero follows the entire envelope as it grows
    canvas: Cell<(i32, i32)>,
    stage: Cell<[u32; 2]>,
    drag: Cell<Option<Drag>>,
    sent: Cell<Option<PreviewZoom>>,
}

impl State {
    pub fn strip(&self) -> RECT {
        self.strip.get()
    }
    pub fn projection(&self) -> Option<PreviewZoom> {
        let percent = self.percent.get();
        (percent != 0).then(|| PreviewZoom {
            percent,
            stage: self.stage.get(),
        })
    }
    pub fn changed(&self) -> bool {
        self.sent.get() != self.projection()
    }
    pub fn request(&self) -> Option<PreviewZoom> {
        // A page update during a gesture only needs an overview. Remember that
        // request too, even when the user returns to the previous percentage.
        let zoom = self.projection().filter(|_| self.drag.get().is_none());
        self.sent.set(zoom);
        zoom
    }
    pub fn reset(&self) {
        self.cancel();
        self.percent.set(0);
        self.canvas.set((0, 0));
    }
    pub fn cancel(&self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        unsafe {
            let _ = KillTimer(Some(drag.hwnd), TIMER_ZOOM);
            if GetCapture() == drag.hwnd {
                let _ = ReleaseCapture();
            }
        }
        true
    }

    // The base rectangle is pinned by the original navigation owner. Only
    // a zoom gesture changes size; arriving frames never move the panel.
    pub(super) fn layout(
        &self,
        base: RECT,
        work: RECT,
        dpi: u32,
        dimensions: (u32, u32),
        panoramic: bool,
    ) -> RECT {
        if !panoramic {
            return base;
        }
        self.dpi.set(dpi);
        let bw = base.right - base.left;
        let bh = base.bottom - base.top;
        let border = 2 * px(24, dpi) + 10;
        let chrome = border + px(48, dpi) + 2 * px(28, dpi);
        let fit = |room: i32, n: u32| {
            ((i64::from(room.max(1)) * 100) / i64::from(n.max(1))).clamp(0, 100) as u32
        };
        self.fit
            .set(fit(bw - border, dimensions.0).min(fit(bh - chrome, dimensions.1)));
        let (cw, ch) = self.canvas.get();
        let gap = px(12, dpi);
        let bounds = crate::desktop::modal_shell::aa::inset(work, gap);
        let width = (cw + border)
            .max(bw)
            .min((bounds.right - bounds.left).max(bw));
        let height = (ch + chrome)
            .max(bh)
            .min((bounds.bottom - bounds.top).max(bh));
        let left = base.left.min(bounds.right - width).max(bounds.left);
        // Keep the slider under the cursor even when expanding into the
        // opposite side of the work area. Finish the vertical fit on release.
        let top = self.drag.get().map_or_else(
            || base.top.min(bounds.bottom - height).max(bounds.top),
            |d| d.top,
        );
        let bottom = (top + height).min(bounds.bottom).max(top + bh);
        let x = (base.left - left).clamp(0, width - bw);
        self.strip.set(RECT {
            left: x,
            top: px(48, dpi),
            right: x + bw,
            bottom: px(48, dpi) + px(28, dpi),
        });
        self.stage.set([
            (width - border).max(1) as u32,
            (bottom - top - chrome).max(1) as u32,
        ]);
        RECT {
            left,
            top,
            right: left + width,
            bottom,
        }
    }

    pub(super) unsafe fn add_region(&self, combined: HRGN) -> Result<()> {
        let r = self.strip();
        let part = OwnedRegion(CreateRectRgn(r.left, r.top, r.right, r.bottom));
        if part.0.is_invalid()
            || CombineRgn(Some(combined), Some(combined), Some(part.0), RGN_OR) == RGN_ERROR
        {
            return Err(Error::from_win32());
        }
        Ok(())
    }
    fn contains(&self, p: POINT) -> bool {
        let r = self.strip();
        (r.left..r.right).contains(&p.x) && (r.top..r.bottom).contains(&p.y)
    }
    fn range(&self) -> (i32, i32) {
        let r = self.strip();
        let dpi = self.dpi.get();
        let lo = r.left + px(26, dpi);
        (lo, (r.right - px(70, dpi)).max(lo + 1))
    }
    fn update(&self, x: i32) -> bool {
        let Some(drag) = self.drag.get() else {
            return false;
        };
        let (lo, hi) = drag.range;
        let part = (x.clamp(lo, hi) - lo) as u32;
        let span = (hi - lo) as u32;
        let value = if part == 0 {
            0
        } else if drag.fit == 100 {
            100
        } else {
            drag.fit + ((100 - drag.fit) * part + span / 2).div_euclid(span).max(1)
        };
        self.apply(value, drag.envelope)
    }
    fn apply(&self, value: u32, envelope: (u32, u32)) -> bool {
        if self.percent.replace(value) == value {
            return false;
        }
        let scale = |n: u32| ((i64::from(n) * i64::from(value) + 50) / 100) as i32;
        self.canvas.set((scale(envelope.0), scale(envelope.1)));
        true
    }

    pub(super) unsafe fn message(
        &self,
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        mut p: POINT,
        input: &Input,
    ) -> bool {
        let enabled = || {
            !input.finish.pending()
                && !input.recording.finalized()
                && !crate::desktop::capture_input::finish_route::suspended(hwnd)
        };
        let done;
        match msg {
            WM_SETCURSOR if wp.0 == hwnd.0 as usize && enabled() => {
                if GetCursorPos(&mut p).is_err()
                    || !ScreenToClient(hwnd, &mut p).as_bool()
                    || !self.contains(p)
                {
                    return false;
                }
                let shape = match self.hit(p.x) {
                    Hit::Rail => IDC_SIZEWE,
                    Hit::Step(_) => IDC_HAND,
                    Hit::Label => IDC_ARROW,
                };
                if let Ok(cursor) = LoadCursorW(None, shape) {
                    SetCursor(Some(cursor));
                    SetWindowLongPtrW(hwnd, WINDOW_LONG_PTR_INDEX(DWLP_MSGRESULT as i32), 1);
                }
                return true;
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK if self.contains(p) => {
                if !enabled() || !GetCapture().is_invalid() {
                    return true;
                }
                let Some(envelope) = input
                    .recording
                    .minimap
                    .borrow()
                    .as_ref()
                    .map(|m| m.envelope_size)
                else {
                    return true;
                };
                match self.hit(p.x) {
                    Hit::Label => return true,
                    Hit::Step(delta) => {
                        if self.step(delta, envelope) {
                            input.recording.nav.pin(hwnd);
                            refresh(hwnd);
                            if IsWindow(Some(hwnd)).as_bool() && enabled() && self.changed() {
                                recording::request_detail(hwnd, input);
                            }
                        }
                        return true;
                    }
                    Hit::Rail => {}
                }
                let mut origin = POINT::default();
                if !ClientToScreen(hwnd, &mut origin).as_bool() {
                    return true;
                }
                input.recording.nav.pin(hwnd);
                SetCapture(hwnd);
                if GetCapture() != hwnd {
                    return true;
                }
                let (a, b) = self.range();
                self.drag.set(Some(Drag {
                    hwnd,
                    top: origin.y,
                    range: (origin.x + a, origin.x + b),
                    fit: self.fit.get(),
                    envelope,
                }));
                done = SetTimer(Some(hwnd), TIMER_ZOOM, 32, None) == 0;
            }
            WM_MOUSEMOVE | WM_LBUTTONUP if self.drag.get().is_some() => {
                done = msg == WM_LBUTTONUP || wp.0 & 1 == 0;
            }
            WM_TIMER if wp.0 == TIMER_ZOOM && self.drag.get().is_some() => {
                if enabled() && GetCapture() == hwnd && GetCursorPos(&mut p).is_ok() {
                    done = GetAsyncKeyState(VK_LBUTTON.0 as i32) >= 0;
                    if self.update(p.x) && !done {
                        refresh(hwnd);
                    }
                    if !done {
                        return true;
                    }
                } else {
                    done = true;
                }
            }
            WM_CANCELMODE | WM_CAPTURECHANGED if self.drag.get().is_some() => {
                done = true;
            }
            _ => return false,
        }
        let change = matches!(
            msg,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_MOUSEMOVE | WM_LBUTTONUP
        ) && enabled()
            && GetCapture() == hwnd
            && ClientToScreen(hwnd, &mut p).as_bool()
            && self.update(p.x);
        if done {
            self.cancel();
        }
        if change || done {
            refresh(hwnd);
        }
        if done && IsWindow(Some(hwnd)).as_bool() && enabled() && self.changed() {
            recording::request_detail(hwnd, input);
        }
        true
    }

    pub(super) unsafe fn paint(
        &self,
        dc: HDC,
        font: HGDIOBJ,
        colors: &neuro_mini_ui::theme::Colors,
    ) {
        use crate::desktop::modal_shell::{aa, bgr};
        let r = self.strip();
        let dpi = self.dpi.get();
        let (a, b) = self.range();
        let y = (r.top + r.bottom) / 2;
        let fit = self.drag.get().map_or(self.fit.get(), |d| d.fit);
        let value = self.percent.get();
        let thumb = if value == 100 {
            b
        } else if value == 0 {
            a
        } else {
            a + ((b - a) * value.saturating_sub(fit) as i32) / (100 - fit as i32).max(1)
        };
        aa::fill(dc, r, colors.panel);
        let half = px(2, dpi);
        let rail = RECT {
            left: a,
            top: y - half,
            right: b,
            bottom: y + half,
        };
        aa::fill(dc, rail, colors.edge);
        if thumb > a {
            aa::fill(
                dc,
                RECT {
                    right: thumb,
                    ..rail
                },
                colors.accent,
            );
        }
        let radius = px(if self.drag.get().is_some() { 7 } else { 6 }, dpi);
        aa::rounded(
            dc,
            RECT {
                left: thumb - radius,
                top: y - radius,
                right: thumb + radius,
                bottom: y + radius,
            },
            radius,
            colors.accent,
            colors.accent,
        );
        let old = SelectObject(dc, font);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, bgr(colors.text));
        let label = if value == 0 && fit == 0 {
            "<1%".to_string()
        } else {
            format!("{}%", if value == 0 { fit } else { value })
        };
        for (left, right, text) in [
            (r.left, a - px(5, dpi), "−"),
            (b + px(6, dpi), b + px(24, dpi), "+"),
            (b + px(24, dpi), r.right, &label),
        ] {
            DrawTextW(
                dc,
                &mut text.encode_utf16().collect::<Vec<_>>(),
                &mut RECT { left, right, ..r },
                DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
        }
        SelectObject(dc, old);
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn zoom_keeps_track_on_scaled_negative_monitor_and_refreshes_after_intervening_overview() {
    let s = State::default();
    let work = RECT {
        left: -1920,
        top: -400,
        right: 0,
        bottom: 640,
    };
    let base = RECT {
        left: -420,
        top: 120,
        right: -60,
        bottom: 520,
    };
    let envelope = (1400, 24_000);
    let layout = || s.layout(base, work, 144, envelope, true);
    assert_eq!(layout(), base);
    let (a, b) = s.range();
    let drag = Drag {
        hwnd: HWND::default(),
        top: base.top,
        range: (base.left + a, base.left + b),
        fit: s.fit.get(),
        envelope,
    };
    s.drag.set(Some(drag));
    assert!(s.update(drag.range.1 + 200));
    let during = layout();
    assert_eq!(during.top, base.top);
    assert_eq!(during.left + s.range().0, drag.range.0);
    assert_eq!(during.left + s.range().1, drag.range.1);
    s.drag.set(None);
    let expanded = layout();
    assert!(expanded.top >= work.top && expanded.bottom <= work.bottom);
    assert!(expanded.left >= work.left && expanded.right <= work.right);
    let full = s.request().unwrap();
    assert_eq!(full.percent, 100);
    assert_eq!(full.stage[0], 1400);
    assert!(full.stage[1] < envelope.1);
    s.drag.set(Some(drag));
    assert_eq!(s.request(), None);
    s.drag.set(None);
    assert!(s.changed());
    assert_eq!(s.request(), Some(full));
    s.reset();
    assert_eq!(layout(), base);
}
