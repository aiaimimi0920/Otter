//! In-place, read-only PNG proof. Keep one immutable output until Back or a successful save.
use super::*;
use layout::{contains, rect};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F as Rect;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Back,
    Fit,
    Save,
    Page,
    Thumb,
}

pub(super) struct Reader {
    pub action: Action,
    pub image: Image,
    fit: bool,
    scroll: f32,
    hover: Option<Part>,
    drag: Option<(Part, f32)>,
    focus: Option<Part>,
}

fn buttons(l: Layout) -> [(Part, Rect); 3] {
    [
        (Part::Back, rect(16., 11., 132., 45.)),
        (Part::Fit, rect(l.w - 264., 11., l.w - 152., 45.)),
        (Part::Save, rect(l.w - 142., 11., l.w - 16., 45.)),
    ]
}

fn page(l: Layout) -> Rect {
    rect(22., 68., l.w - 22., l.h - 42.)
}

impl Reader {
    #[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
    pub(super) fn position(&self) -> (bool, f32) {
        (self.fit, self.scroll)
    }
    fn extent(&self, l: Layout) -> f32 {
        let r = page(l);
        if self.fit {
            return 0.;
        }
        ((r.right - r.left) * self.image.height as f32 / self.image.width as f32
            - (r.bottom - r.top))
            .max(0.)
    }
    fn thumb(&self, l: Layout) -> Option<Rect> {
        let max = self.extent(l);
        if max <= 0. {
            return None;
        }
        let r = page(l);
        let h = r.bottom - r.top;
        let size = (h * h / (h + max)).max(28.);
        let y = r.top + (h - size) * self.scroll / max;
        Some(rect(l.w - 16., y, l.w - 5., y + size))
    }
    fn hit(&self, l: Layout, p: Pos) -> Option<Part> {
        if self.thumb(l).is_some_and(|r| contains(r, p)) {
            return Some(Part::Thumb);
        }
        if contains(page(l), p) {
            return Some(Part::Page);
        }
        buttons(l)
            .into_iter()
            .find(|(_, r)| contains(*r, p))
            .map(|(b, _)| b)
    }
    pub(super) fn resize(&mut self, l: Layout) -> bool {
        self.scroll = self.scroll.min(self.extent(l));
        self.hover = None;
        self.drag.take().is_some()
    }
    pub(super) unsafe fn paint(&self, p: &paint::Painter, s: &ReviewState) -> Result<()> {
        let l = s.layout;
        use crate::desktop::chrome_skin::{self, Command};
        let c = crate::desktop::strip_theme::current().colors();
        let locked = s.modal || s.work.is_some();
        let stale = s.transfer.pending();
        let r = page(l);
        let img = &self.image;
        let dst = if self.fit || self.extent(l) <= 0. {
            layout::fit(r, img.width, img.height)
        } else {
            rect(
                r.left,
                r.top - self.scroll,
                r.right,
                r.bottom + self.extent(l) - self.scroll,
            )
        };
        {
            let _clip = crate::desktop::render_frame::Clip::push(&p.rt, &r);
            p.image(img, dst, true)?;
        }
        if let Some(thumb) = self.thumb(l) {
            p.tile(
                thumb,
                if self.hover == Some(Part::Thumb) {
                    c.accent
                } else {
                    c.scroll
                },
                0,
                0.,
            );
        }
        p.fill(rect(0., 0., l.w, 56.), c.panel);
        p.fill(rect(0., 55., l.w, 56.), c.line);
        let title = text(if self.action == Action::ExportInlinePng {
            "sop-export-inline-short"
        } else {
            "sop-export-png-short"
        });
        p.label(
            &format!("{title}    {} × {}", img.width, img.height),
            rect(144., 0., l.w - 272., 56.),
            c.text,
            14.,
            true,
            false,
        )?;
        for (part, b) in buttons(l) {
            let key = match part {
                Part::Back => "sop-preview-back",
                Part::Fit if self.fit => "sop-preview-width",
                Part::Fit => "sop-preview-fit",
                _ => "sop-preview-save",
            };
            let enabled = !locked && !(stale && part == Part::Save);
            let hot = self.hover == Some(part);
            let down = hot && self.drag.is_some_and(|(v, _)| v == part);
            let role = if part == Part::Save {
                Command::Primary
            } else {
                Command::Standard
            };
            let fg = p.action_face(
                b,
                role,
                chrome_skin::interaction(enabled, hot, down),
                self.focus == Some(part),
            );
            p.label(text(key), b, fg, 13., true, true)?;
        }
        let hint = if locked {
            s.status.unwrap_or("sop-review-exporting")
        } else if stale {
            "sop-preview-changed"
        } else {
            "sop-preview-hint"
        };
        p.label(
            text(hint),
            rect(16., l.h - 40., l.w - 16., l.h),
            if stale { c.accent } else { c.muted },
            13.,
            false,
            true,
        )
    }
}

pub(super) unsafe fn show(hwnd: HWND, action: Action, image: Image) {
    let edits = update(|s| {
        s.reader = Some(Reader {
            action,
            image,
            fit: false,
            scroll: 0.,
            hover: None,
            drag: None,
            focus: None,
        });
        s.hover = None;
        s.edits
    });
    if let Some(edits) = edits {
        let _ = SetFocus(Some(hwnd));
        for e in edits {
            let _ = ShowWindow(e, SW_HIDE);
        }
    }
}

pub(super) unsafe fn back(hwnd: HWND) {
    let Some(edits) = update(|s| {
        s.reader = None;
        s.painter = None; // release the full-size GPU/D2D copy as well as the pixels
        s.status = None;
        s.edits
    }) else {
        return;
    };
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    for e in edits {
        let _ = ShowWindow(e, SW_SHOWNOACTIVATE);
    }
    fields::sync(false);
    jobs::refresh(hwnd);
}

unsafe fn invoke(hwnd: HWND, part: Part) {
    match part {
        Part::Back => back(hwnd),
        Part::Save => {
            if let Some(action) = read(|s| {
                s.reader
                    .as_ref()
                    .filter(|_| !s.transfer.pending())
                    .map(|v| v.action)
            })
            .flatten()
            {
                jobs::export(hwnd, action);
            }
        }
        Part::Fit => {
            update(|s| {
                if let Some(v) = &mut s.reader {
                    v.fit = !v.fit;
                }
            });
            redraw(hwnd);
        }
        _ => (),
    }
}

pub(super) unsafe fn key(hwnd: HWND, key: VIRTUAL_KEY, repeat: bool) -> bool {
    let backwards = GetKeyState(VK_SHIFT.0 as i32) < 0;
    let part = update(|s| {
        let v = s.reader.as_mut()?;
        let l = s.layout;
        let max = v.extent(l);
        let jump = (page(l).bottom - page(l).top) * 0.9;
        match key {
            VK_ESCAPE if !repeat => return Some(Part::Back),
            VK_RETURN | VK_SPACE if !repeat => return v.focus,
            VK_TAB => {
                let items = buttons(l);
                let next = items
                    .iter()
                    .position(|(b, _)| Some(*b) == v.focus)
                    .map_or(if backwards { 2 } else { 0 }, |i| {
                        (i + if backwards { 2 } else { 1 }) % 3
                    });
                v.focus = Some(items[next].0);
            }
            VK_UP => v.scroll -= 48.,
            VK_DOWN => v.scroll += 48.,
            VK_PRIOR => v.scroll -= jump,
            VK_NEXT => v.scroll += jump,
            VK_HOME => v.scroll = 0.,
            VK_END => v.scroll = max,
            _ => return None,
        }
        if !v.fit {
            v.scroll = v.scroll.clamp(0., max);
        }
        None
    })
    .flatten();
    if let Some(part) = part {
        invoke(hwnd, part);
    }
    redraw(hwnd);
    true
}

pub(super) unsafe fn pointer(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    if msg == WM_MOUSEMOVE {
        let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            ..Default::default()
        });
    }
    let mut capture = false;
    let mut release = false;
    let mut changed = true;
    let part = update(|s| {
        if s.work.is_some() || s.modal {
            return None;
        }
        let v = s.reader.as_mut()?;
        let l = s.layout;
        let scale = 96. / l.dpi;
        let p = (
            lp.0 as i16 as f32 * scale,
            (lp.0 >> 16) as i16 as f32 * scale,
        );
        let max = v.extent(l);
        let hit = v.hit(l, p);
        match msg {
            WM_MOUSEWHEEL if v.drag.is_none() && !v.fit => {
                v.scroll = (v.scroll - (wp.0 >> 16) as i16 as f32 * 0.8).clamp(0., max);
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                v.drag = hit.map(|part| (part, p.1));
                v.focus = None;
                capture = hit.is_some();
            }
            WM_LBUTTONUP => {
                release = true;
                return v
                    .drag
                    .take()
                    .map(|(part, _)| part)
                    .filter(|b| Some(*b) == hit);
            }
            WM_MOUSEMOVE => {
                changed = v.hover != hit;
                v.hover = hit;
                if let Some((part, y)) = v.drag {
                    let delta = match part {
                        Part::Thumb => {
                            let t = v.thumb(l)?;
                            (p.1 - y) * max
                                / ((page(l).bottom - page(l).top) - (t.bottom - t.top)).max(1.)
                        }
                        Part::Page if !v.fit => y - p.1,
                        _ => return None,
                    };
                    v.scroll = (v.scroll + delta).clamp(0., max);
                    v.drag = Some((part, p.1));
                    changed = true;
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                v.drag = None;
                release = msg == WM_CANCELMODE;
            }
            WM_MOUSELEAVE => v.hover = None,
            _ => (),
        }
        None
    })
    .flatten();
    if capture {
        SetCapture(hwnd);
    }
    if release && GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if let Some(part) = part {
        invoke(hwnd, part);
    }
    if changed {
        redraw(hwnd);
    }
}
