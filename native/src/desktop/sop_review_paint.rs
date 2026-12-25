//! Tutorial editor chrome; direct drawing, native fields and hit tests consume the same layout.
use super::*;
use crate::desktop::{quick_access_paint::color, render_frame, sop_review_icons::draw_icon};
use layout::{fit, inset, rect, HEAD};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
type Rect = D2D_RECT_F;
#[path = "sop_review_canvas.rs"]
mod canvas;
pub(super) use canvas::Painter;

const BASE: u32 = 0x090c11;
const PANEL: u32 = 0x0e1218;
const LINE: u32 = 0x29313b;
const MUTED: u32 = 0x9fa8b2;
const GREEN: u32 = 0x42d886;
const SIGNAL: u32 = 0xd9ff38;
const DANGER: u32 = 0xff627d;
const HOVER: u32 = 0x18222c;
pub(super) const CONTROL: u32 = 0x111720;
pub(super) const TEXT: u32 = 0xf7f8ef;

fn caption(a: Action, focus: bool) -> &'static str {
    text(match a {
        Action::ToggleCrop => {
            if focus {
                "sop-review-focused"
            } else {
                "sop-review-full"
            }
        }
        Action::Mask => "sop-review-mask-short",
        Action::ClearMasks => "sop-review-clear-short",
        Action::OpenInPin => "sop-review-pin-short",
        Action::DeepEdit => "sop-review-deep-short",
        Action::ExportInlinePng => "sop-export-inline-short",
        Action::DeleteStep => "sop-review-delete-short",
        Action::ExportLongPng => "sop-export-png-short",
        Action::ExportMarkdown => "sop-export-md-short",
        Action::ExportHtml => "sop-export-html-short",
        Action::ExportPrint => "sop-export-print-short",
        _ => return "",
    })
}

pub(super) unsafe fn paint(hwnd: HWND, dc: HDC) {
    let mut rc = RECT::default();
    if GetClientRect(hwnd, &mut rc).is_err() || rc.right <= 0 || rc.bottom <= 0 {
        return;
    }
    let focus = GetFocus();
    let ok = update(|s| {
        if s.painter.is_none() {
            s.painter = Painter::new().ok();
        }
        let Some(p) = &s.painter else {
            return false;
        };
        let dpi = s.layout.dpi;
        p.rt.SetDpi(dpi, dpi);
        if p.rt.BindDC(dc, &rc).is_ok() && render_frame::draw(&p.rt, || p.draw(s, focus)).is_ok() {
            return true;
        }
        s.painter = None;
        false
    });
    if ok != Some(true) {
        // In particular, never leave an old unmasked preview on a lost device.
        SetDCBrushColor(dc, crate::desktop::pin_layer_tree_paint::gdi_rgb(BASE));
        FillRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

impl Painter {
    unsafe fn draw(&self, s: &ReviewState, focus: HWND) -> Result<()> {
        let l = s.layout;
        self.rt.Clear(Some(&color(BASE, 1.)));
        if let Some(view) = &s.reader {
            return view.paint(self, s);
        }
        self.fill(rect(0., 0., l.w, HEAD), PANEL);
        self.fill(rect(0., HEAD, l.rail, l.foot), 0x070a0f);
        self.fill(rect(0., l.foot, l.w, l.h), PANEL);
        self.fill(rect(0., HEAD - 1., l.w, HEAD), LINE);
        self.fill(rect(0., l.foot, l.w, l.foot + 1.), LINE);
        self.fill(rect(l.rail - 1., 0., l.rail, l.foot), LINE);
        self.fill(rect(17., 18., 20., 38.), SIGNAL);
        self.label(
            text("sop-review-steps"),
            rect(30., 0., l.rail - 64., HEAD),
            TEXT,
            16.,
            true,
            false,
        )?;
        self.tile(rect(l.rail - 56., 15., l.rail - 16., 41.), HOVER, LINE, 1.);
        self.label(
            &s.doc.steps.len().to_string(),
            rect(l.rail - 56., 15., l.rail - 16., 41.),
            TEXT,
            13.,
            true,
            true,
        )?;
        for (i, key) in [
            "sop-review-guide",
            "sop-review-step-title",
            "sop-review-step-note",
            "sop-review-serial",
        ]
        .into_iter()
        .enumerate()
        {
            let r = l.fields[i];
            let active = focus == s.edits[i];
            let fg = if active { SIGNAL } else { MUTED };
            self.label(
                text(key),
                rect(
                    if i == 3 { r.left - 46. } else { l.rail + 16. },
                    r.top,
                    r.left - 4.,
                    r.top + 34.,
                ),
                fg,
                13.,
                false,
                false,
            )?;
            self.tile(
                r,
                CONTROL,
                if active { SIGNAL } else { LINE },
                if active { 2. } else { 1. },
            );
        }
        for (a, r) in l.buttons() {
            self.button(s, a, r, focus == s.hwnd && s.focus == Focus::Button(a))?;
        }
        self.rows(s, focus == s.hwnd && s.focus == Focus::List)?;
        self.preview(s)?;
        let (k, fg) = status(s, focus);
        self.fill(
            rect(
                l.status.left,
                l.status.top + (l.status.bottom - l.status.top) / 2. - 3.,
                l.status.left + 6.,
                l.status.top + (l.status.bottom - l.status.top) / 2. + 3.,
            ),
            fg,
        );
        self.label(
            text(k),
            Rect {
                left: l.status.left + 14.,
                ..l.status
            },
            fg,
            12.5,
            false,
            false,
        )
    }
    unsafe fn button(&self, s: &ReviewState, a: Action, r: Rect, focus: bool) -> Result<()> {
        let hit = Hit::Button(a);
        let enabled = s.enabled(hit);
        let hot = s.hover == Some(hit);
        let down = hot && s.press.is_some_and(|p| p.hit == hit);
        let active = (s.mask && a == Action::Mask)
            || (a == Action::ToggleCrop
                && s.step().is_some_and(|t| t.crop_mode == StepCropMode::Focus));
        let primary = matches!(a, Action::ExportLongPng | Action::PreviewGuide);
        let (bg, fg, edge) = if !enabled {
            (0x10151b, 0x65707d, 0x1e2630)
        } else if primary {
            (
                if down {
                    0xb5d930
                } else if hot {
                    0xe5ff7a
                } else {
                    SIGNAL
                },
                BASE,
                SIGNAL,
            )
        } else if a == Action::DeleteStep {
            (if hot { 0x3c1724 } else { 0x21131c }, DANGER, 0x532031)
        } else if active {
            (if hot { 0x303e22 } else { 0x202918 }, SIGNAL, 0x52632b)
        } else {
            (
                if down {
                    0x243548
                } else if hot {
                    HOVER
                } else {
                    CONTROL
                },
                TEXT,
                if hot { 0x49596a } else { LINE },
            )
        };
        if focus && enabled {
            self.tile(inset(r, -3.), BASE, SIGNAL, 1.5);
        }
        self.tile(r, bg, edge, 1.);
        let name = caption(a, active);
        let icon = (r.right - r.left) >= 118. || name.is_empty();
        if icon {
            let x = if name.is_empty() {
                (r.left + r.right) / 2.
            } else {
                r.left + 17.
            };
            draw_icon(
                &self.rt,
                &self.brush,
                a,
                x,
                (r.top + r.bottom) / 2.,
                color(fg, 1.),
            );
        }
        let narrow = r.right - r.left < 86.;
        self.label(
            name,
            Rect {
                left: r.left + if icon { 24. } else { 2. },
                right: r.right - if icon { 5. } else { 2. },
                ..r
            },
            fg,
            if narrow { 12. } else { 13. },
            primary || active,
            true,
        )
    }
    unsafe fn rows(&self, s: &ReviewState, focus: bool) -> Result<()> {
        let l = s.layout;
        let _clip = render_frame::Clip::push(&self.rt, &l.list);
        let len = s.doc.steps.len();
        for i in l.visible(len, s.scroll) {
            let step = &s.doc.steps[i];
            let r = l.row(i, s.scroll);
            let selected = i == s.selected;
            let hot = matches!(s.hover,Some(Hit::Row(j)|Hit::Arrow(j,_)) if i==j);
            let dropping = hot && s.press.is_some_and(|p| matches!(p.hit,Hit::Row(j) if j!=i));
            let (bg, fg, sub) = if selected {
                (0xf3f5f1, 0x20252b, 0x596471)
            } else {
                (if hot { HOVER } else { PANEL }, TEXT, MUTED)
            };
            let ring = if dropping || (focus && selected) {
                SIGNAL
            } else {
                bg
            };
            self.tile(r, bg, ring, 2.);
            let x = r.left;
            self.label(
                &format!("{:02}", step.number(i)),
                rect(x + 2., r.top, x + 32., r.bottom),
                fg,
                12.,
                true,
                true,
            )?;
            let mut start = x + 33.;
            if l.rail >= 248. {
                let thumb = rect(start, r.top + 11., start + 55., r.bottom - 11.);
                self.tile(thumb, BASE, LINE, 1.);
                if let Some(img) = s.preview.thumbnail(step.id) {
                    self.image(img, fit(inset(thumb, 2.), img.width, img.height), false)?;
                }
                start += 64.;
            }
            let end = r.right - 28.;
            let title = if step.title.trim().is_empty() {
                text("sop-review-untitled")
            } else {
                step.title.trim()
            };
            self.label(
                title,
                rect(start, r.top + 6., end, r.top + 31.),
                fg,
                13.,
                true,
                false,
            )?;
            let details = if step.has_masks() {
                text("sop-review-masked")
            } else {
                caption(Action::ToggleCrop, step.crop_mode == StepCropMode::Focus)
            };
            self.label(
                details,
                rect(start, r.top + 30., end, r.bottom - 6.),
                sub,
                11.5,
                false,
                false,
            )?;
            for (a, b) in l.arrows(i, s.scroll) {
                let hit = Hit::Arrow(i, a);
                let on = s.enabled(hit);
                if s.hover == Some(hit) && on {
                    self.tile(b, if selected { 0xd8ddd6 } else { 0x283645 }, LINE, 0.);
                }
                draw_icon(
                    &self.rt,
                    &self.brush,
                    a,
                    (b.left + b.right) / 2.,
                    (b.top + b.bottom) / 2.,
                    color(fg, if on { 0.85 } else { 0.22 }),
                );
            }
        }
        if let Some(r) = l.thumb(len, s.scroll) {
            self.tile(
                inset(r, 1.),
                if s.hover == Some(Hit::Thumb) {
                    MUTED
                } else {
                    0x45515e
                },
                LINE,
                0.,
            );
        }
        Ok(())
    }
    unsafe fn preview(&self, s: &ReviewState) -> Result<()> {
        let stage = s.layout.stage;
        self.tile(stage, 0x06080d, if s.mask { SIGNAL } else { LINE }, 1.);
        let Some((image, dst)) = s.preview.current().zip(s.stage_image()) else {
            let label = if s.step().is_none() {
                "sop-review-empty"
            } else if s.preview.failed() {
                "sop-review-load-failed"
            } else if s.work.is_some() {
                "sop-review-exporting"
            } else {
                "sop-review-loading"
            };
            return self.label(text(label), stage, MUTED, 14., false, true);
        };
        let clip = render_frame::Clip::push(&self.rt, &inset(stage, 8.));
        self.image(image, dst, true)?;
        if let Some(p) = s.press.filter(|p| {
            (s.mask || s.inspection.scale() <= 1.)
                && p.hit == Hit::Stage
                && layout::contains(dst, p.start)
        }) {
            let _clip = render_frame::Clip::push(&self.rt, &dst);
            let r = rect(
                p.start.0.min(p.end.0),
                p.start.1.min(p.end.1),
                p.start.0.max(p.end.0),
                p.start.1.max(p.end.1),
            );
            if s.mask {
                self.fill(r, BASE);
            }
            self.brush.SetColor(&color(SIGNAL, 1.));
            self.rt.DrawRectangle(&r, &self.brush, 1.5, None);
        }
        drop(clip);
        let zoom = s.inspection.scale();
        let size = if zoom > 1. {
            format!("{zoom:.2}×")
        } else {
            format!("{} × {}", image.width, image.height)
        };
        let meta = format!(
            "{:02} / {:02}     {size}",
            s.selected + 1,
            s.doc.steps.len()
        );
        self.label(
            &meta,
            rect(
                stage.left,
                stage.bottom,
                stage.left + 173.,
                stage.bottom + 32.,
            ),
            MUTED,
            12.,
            false,
            false,
        )?;
        let hint = if s.mask {
            "sop-review-mask-hint"
        } else if zoom > 1. {
            "sop-review-zoom-hint"
        } else {
            "sop-review-marker-hint"
        };
        self.label(
            text(hint),
            rect(
                stage.left + 173.,
                stage.bottom,
                stage.right,
                stage.bottom + 32.,
            ),
            if s.mask { SIGNAL } else { MUTED },
            12.,
            false,
            false,
        )
    }
}

fn status(s: &ReviewState, focus: HWND) -> (&'static str, u32) {
    if !s.busy() {
        if let Some(Hit::Button(a) | Hit::Arrow(_, a)) = s.hover.filter(|h| s.enabled(*h)) {
            return (a.label_key(), TEXT);
        }
    }
    if let Some(k) = s.status {
        let c = match k {
            "sop-review-failed"
            | "sop-review-field-limit"
            | "sop-review-import-failed"
            | "sop-review-sync-failed"
            | "sop-review-pin-failed"
            | "sop-review-load-failed" => DANGER,
            "sop-review-saved" | "sop-review-pin-ready" => GREEN,
            _ => TEXT,
        };
        return (k, c);
    }
    if focus == s.edits[3] {
        return ("sop-review-serial-hint", MUTED);
    }
    if s.mask {
        return ("sop-review-mask-hint", SIGNAL);
    }
    if focus == s.hwnd {
        if let Focus::Button(a) = s.focus {
            if s.enabled(Hit::Button(a)) {
                return (a.label_key(), TEXT);
            }
        }
    }
    if s.step().is_none() {
        return ("sop-review-empty", MUTED);
    }
    ("sop-review-reorder", MUTED)
}
