//! Per-pin hover. Retain only scalar distances; read two strips from the
//! confirmed clean presentation, never from an editor or capture source.
use super::{canvas::Canvas, display_snapshot, State};
use windows::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Gdi::*,
        },
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
#[path = "pixel_ruler_collection.rs"]
pub(super) mod collection;
#[path = "pixel_ruler_drag.rs"]
mod drag;
#[path = "pixel_ruler_geometry.rs"]
mod geometry;
#[path = "pixel_ruler_render.rs"]
mod render;
pub(super) use drag::gesture;
use geometry::{Geometry, Reading};
#[cfg(test)]
pub(super) fn local_extent(c: &Canvas, client: [u32; 2], dpi: u32) -> Option<([f64; 2], [u32; 2])> {
    Geometry::local(c, client, dpi).map(|g| (g.extent, g.output))
}
pub(super) const TOGGLE: usize = 0x2ced;
pub(super) const TOLERANCE: usize = 0x2cee;
#[derive(Default)]
pub(super) struct Hud {
    pub enabled: bool,
    pub tolerance: u8,
    pointer: Option<[i32; 2]>,
    view: Option<(display_snapshot::Stamp, Geometry, u64)>,
    hover_missed: bool,
    pub reading: Option<Reading>,
    pub list: collection::List,
    pub presentation: bool,
}
impl Hud {
    #[cfg(test)]
    pub(super) fn segment_size(&self) -> Option<[u32; 2]> {
        if !self.enabled {
            return None;
        }
        self.list
            .draft
            .as_ref()
            .filter(|d| !d.invalid)
            .map(|d| &d.mark)
            .or_else(|| self.list.marks.last())
            .map(|m| m.size())
    }
    fn clear(&mut self) {
        self.hover_missed = false;
        self.view = None;
        self.reading = None;
    }
    pub(super) unsafe fn paint(
        &self,
        t: &ID2D1RenderTarget,
        brush: &ID2D1SolidColorBrush,
        viewport: crate::viewport::Viewport,
    ) -> windows::core::Result<()> {
        if self.presentation && self.list.visible(self.enabled) {
            render::paint(&self.list, t, brush, viewport)?;
        }
        if !self.enabled || self.list.draft.is_some() || !self.list.marks.is_empty() {
            return Ok(());
        }
        self.paint_hover(t, brush);
        Ok(())
    }
    unsafe fn paint_hover(&self, t: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush) {
        if !self.enabled {
            return;
        }
        let Some(r) = self.reading else {
            return;
        };
        let scale = 96. / r.dpi as f32;
        let pt = |x: f32, y: f32| D2D_POINT_2F {
            x: x * scale,
            y: y * scale,
        };
        let [x, y] = r.point.map(|i| i as f32 + 0.5);
        let [l, u, b, d] = r.edges.map(|n| n as f32);
        let prev = brush.GetColor();
        for (value, width) in [(0., 3.), (1., 1.)] {
            brush.SetColor(&D2D1_COLOR_F {
                r: value,
                g: value,
                b: value,
                a: 1.,
            });
            t.DrawLine(pt(l, y), pt(b, y), brush, width, None);
            t.DrawLine(pt(x, u), pt(x, d), brush, width, None);
        }
        let text = crate::ui_text::format(
            "pin-ruler-reading",
            &[
                ("width", r.size[0].into()),
                ("height", r.size[1].into()),
                ("left", r.margins[0].into()),
                ("top", r.margins[1].into()),
                ("right", r.margins[2].into()),
                ("bottom", r.margins[3].into()),
            ],
        );
        brush.SetColor(&prev);
        Self::label(t, brush, &text, [x * scale, y * scale]);
    }

    unsafe fn label(t: &ID2D1RenderTarget, brush: &ID2D1SolidColorBrush, text: &str, at: [f32; 2]) {
        let prev = brush.GetColor();
        let wide: Vec<u16> = text.encode_utf16().collect();
        let size = t.GetSize();
        let max_w = (size.width - 12.).clamp(1., 268.);
        let max_h = (size.height - 8.).max(1.);
        if let Ok(factory) = super::annotation_text::shared_factory() {
            if let Ok(fmt) = factory.CreateTextFormat(
                w!("Segoe UI"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                12.,
                w!(""),
            ) {
                if let Ok(layout) = factory.CreateTextLayout(&wide, &fmt, max_w, max_h) {
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    let _ = layout.GetMetrics(&mut metrics);
                    let width = (metrics.widthIncludingTrailingWhitespace + 12.)
                        .clamp(120., 280.)
                        .min(size.width);
                    let height = (metrics.height + 8.).max(50.).min(size.height);
                    let left = (at[0] + 8.).min(size.width - width).max(0.);
                    let top = (at[1] + 8.).min(size.height - height).max(0.);
                    let rect = D2D_RECT_F {
                        left,
                        top,
                        right: (left + width).min(size.width),
                        bottom: (top + height).min(size.height),
                    };
                    brush.SetColor(&D2D1_COLOR_F {
                        r: 0.,
                        g: 0.,
                        b: 0.,
                        a: 0.88,
                    });
                    t.FillRectangle(&rect, brush);
                    brush.SetColor(&D2D1_COLOR_F {
                        r: 1.,
                        g: 1.,
                        b: 1.,
                        a: 1.,
                    });
                    t.DrawTextLayout(
                        D2D_POINT_2F {
                            x: left + 6.,
                            y: top + 4.,
                        },
                        &layout,
                        brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }
        }
        brush.SetColor(&prev);
    }
}
pub(super) unsafe fn command(hwnd: HWND, s: &State, id: usize) {
    {
        let c = s.canvas.borrow();
        if !c.pinned || s.pin_locked.get() || s.group_locked.get() {
            return;
        }
        let entering = id == TOGGLE && !c.ruler.enabled;
        drop(c);
        if entering {
            // Hand the still-current parked image back before cancelling a
            // draft changes the ruler revision. Otherwise finish sees a stale
            // stamp and quarantines the only visible layer before host paint.
            super::pin_window::animation::stop(hwnd, s);
            if super::pin_window::preview::active(s) {
                return; // Failed preparation retains the safe frame; retry is explicit.
            }
        }
    }
    let mut c = s.canvas.borrow_mut();
    if !c.pinned || s.pin_locked.get() || s.group_locked.get() {
        return;
    }
    if id == TOGGLE {
        c.ruler.enabled = !c.ruler.enabled;
    } else {
        c.ruler.tolerance = match c.ruler.tolerance {
            0 => 8,
            8 => 24,
            _ => 0,
        };
    }
    c.ruler.clear();
    let release = c.ruler.list.cancel();
    c.ruler.pointer = None;
    drop(c);
    if release && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
}
pub(super) unsafe fn shortcut(hwnd: HWND, s: &State, wp: WPARAM, lp: LPARAM) -> bool {
    // A system key addressed to the active pin with no focus HWND can have
    // a clear context bit. Use only its own message queue's modifier state.
    let active_alt =
        GetFocus().is_invalid() && GetActiveWindow() == hwnd && GetKeyState(VK_MENU.0 as i32) < 0;
    if wp.0 != b'R' as usize || (lp.0 & (1 << 29) == 0 && !active_alt) {
        return false;
    }
    toggle_key(hwnd, s, lp)
}
pub(super) unsafe fn toggle_key(hwnd: HWND, s: &State, lp: LPARAM) -> bool {
    if !s.canvas.borrow().pinned {
        return false;
    }
    if lp.0 & (1 << 30) == 0 && !s.group_locked.get() && !s.pin_locked.get() {
        command(hwnd, s, TOGGLE);
        // The app may consume this key before dispatch to either window.
        super::tool_panel::refresh(hwnd);
    }
    true
}
pub(super) unsafe fn observe(hwnd: HWND, s: &State, msg: u32, lp: LPARAM) {
    use windows::Win32::UI::Controls::WM_MOUSELEAVE;
    const WM_NCMOUSELEAVE: u32 = 0x02a2;
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_NCMOUSEMOVE
            | WM_MOUSELEAVE
            | WM_NCMOUSELEAVE
            | WM_KILLFOCUS
            | WM_CANCELMODE
    ) {
        return;
    }
    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return;
    };
    if !c.ruler.enabled {
        return;
    }
    let next = if matches!(msg, WM_MOUSEMOVE | WM_NCMOUSEMOVE) {
        let mut p = POINT {
            x: lp.0 as i16 as i32,
            y: (lp.0 >> 16) as i16 as i32,
        };
        let nc = msg == WM_NCMOUSEMOVE;
        if nc && !ScreenToClient(hwnd, &mut p).as_bool() {
            None
        } else if TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            hwndTrack: hwnd,
            dwFlags: if nc {
                TME_NONCLIENT | TME_LEAVE
            } else {
                TME_LEAVE
            },
            ..Default::default()
        })
        .is_ok()
        {
            Some([p.x, p.y])
        } else {
            None
        }
    } else {
        None
    };
    if next != c.ruler.pointer {
        c.ruler.pointer = next;
        c.ruler.clear();
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
pub(super) fn prepare(c: &mut Canvas, admitted: bool, client: [u32; 2], dpi: u32) {
    c.ruler.list.bind(&c.editor);
    c.ruler.presentation = admitted && display_snapshot::settled(c) && c.pinned && !c.live_pin;
    if c.ruler.list.draft.as_ref().is_some_and(|d| {
        !admitted
            || !d.stamp.matches(c, None)
            || Geometry::local(c, client, dpi) != Some(d.geometry)
    }) {
        if let Some(d) = c.ruler.list.draft.as_mut().filter(|d| d.active) {
            // Hide stale geometry, but retain ownership until button-up or capture loss.
            d.invalid = true;
        } else {
            c.ruler.list.draft = None;
        }
        c.ruler.list.changed();
    }
    if c.ruler.list.draft.is_some() || !c.ruler.list.marks.is_empty() {
        c.ruler.clear();
        return;
    }
    if !c.ruler.enabled || c.ruler.pointer.is_none() {
        return;
    }
    // Other producers, multiplied opacity and transformed/minified/live views
    // do not use this local static-pin coordinate system. Never substitute it.
    let Some(g) = Geometry::local(c, client, dpi).filter(|_| {
        admitted
            && c.pinned
            && !c.live_pin
            && c.extension_views.is_none()
            && c.minified.is_none()
            && c.window_opacity == 1.
            && c.normal_opacity == 1.
            && display_snapshot::settled(c)
    }) else {
        c.ruler.clear();
        return;
    };
    if c.ruler
        .view
        .as_ref()
        .is_some_and(|(s, old, _)| s.matches(c, None) && *old == g)
        && (c.ruler.reading.is_some() || c.ruler.hover_missed)
    {
        return;
    }
    c.ruler.reading = None;
    c.ruler.hover_missed = false;
    c.ruler.view = Some((
        display_snapshot::Stamp::capture(c, None),
        g,
        c.confirmed_paints,
    ));
}
/// Only explicit image/Art output receives committed rulers. Clipboard callers do not use this.
pub(super) fn append_output(
    c: &Canvas,
    editor: &mut crate::editor::Editor,
) -> windows::core::Result<()> {
    if c.ruler.list.visibility == otter_core::pixel_rulers::Visibility::Export
        && c.ruler.list.current(&c.editor)
    {
        render::append(editor, c.ruler.list.marks.iter())?;
    }
    Ok(())
}
pub(super) unsafe fn submitted(hwnd: HWND, s: &State) {
    if !s.canvas.borrow().ruler.enabled
        || !display_snapshot::ready(s)
        || s.resolved_display.borrow().is_some()
    {
        return;
    }
    let mut c = s.canvas.borrow_mut();
    let Some((stamp, g, previous)) = &c.ruler.view else {
        return;
    };
    if c.ruler.hover_missed
        || c.ruler.reading.is_some()
        || c.confirmed_paints <= *previous
        || !stamp.matches(&c, None)
        || GetDpiForWindow(hwnd) != g.dpi
    {
        return;
    }
    if let Some(p) = c.ruler.pointer {
        let reading = g.measure(p, c.ruler.tolerance, |strip| c.ruler_strip(strip));
        // A missing clean strip is not an edge measurement; don't retry in a paint loop.
        c.ruler.hover_missed = reading.is_none();
        c.ruler.reading = reading;
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
