//! Tutorial editor chrome; direct drawing, native fields and hit tests consume the same layout.
use super::*;
use crate::desktop::{quick_access_paint::color, render_frame, sop_review_icons::draw_icon};
use layout::{fit, inset, rect, HEAD};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
type Rect = D2D_RECT_F;
#[path = "sop_review_canvas.rs"]
mod canvas;
pub(super) use canvas::Painter;

use crate::desktop::{
    chrome_skin::{self, Command},
    strip_theme::current,
};
use neuro_mini_ui::theme::{Face, Feedback, Interaction};

// These two inks are part of the drag preview on the screenshot, not window chrome.
const MASK_INK: u32 = 0x090c11;
const MARKER_INK: u32 = 0xd9ff38;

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
        SetDCBrushColor(
            dc,
            crate::desktop::pin_layer_tree_paint::gdi_rgb(current().colors().background),
        );
        FillRect(dc, &rc, HBRUSH(GetStockObject(DC_BRUSH).0));
    }
}

impl Painter {
    unsafe fn draw(&self, s: &ReviewState, focus: HWND) -> Result<()> {
        let l = s.layout;
        let c = current().colors();
        self.rt.Clear(Some(&color(c.background, 1.)));
        if let Some(view) = &s.reader {
            return view.paint(self, s);
        }
        self.fill(rect(0., 0., l.w, HEAD), c.panel);
        self.fill(rect(0., HEAD, l.rail, l.foot), c.rail);
        self.fill(rect(0., l.foot, l.w, l.h), c.panel);
        self.fill(rect(0., HEAD - 1., l.w, HEAD), c.line);
        self.fill(rect(0., l.foot, l.w, l.foot + 1.), c.line);
        self.fill(rect(l.rail - 1., 0., l.rail, l.foot), c.line);
        self.fill(rect(17., 18., 20., 38.), c.accent);
        self.label(
            text("sop-review-steps"),
            rect(30., 0., l.rail - 64., HEAD),
            c.text,
            16.,
            true,
            false,
        )?;
        self.tile(
            rect(l.rail - 56., 15., l.rail - 16., 41.),
            c.control,
            c.line,
            1.,
        );
        self.label(
            &s.doc.steps.len().to_string(),
            rect(l.rail - 56., 15., l.rail - 16., 41.),
            c.text,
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
            let fg = if active { c.accent } else { c.muted };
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
            let field = current().style(
                Face::Field { invalid: false },
                chrome_skin::interaction(true, false, active),
                false,
            );
            self.tile(r, field.fill, field.edge, if active { 2. } else { 1. });
        }
        for (a, r) in l.buttons() {
            self.button(s, a, r, focus == s.hwnd && s.focus == Focus::Button(a))?;
        }
        self.rows(s, focus == s.hwnd && s.focus == Focus::List)?;
        let stage_message = self.preview(s)?;
        let (k, fg) = status(s, focus);
        if k == stage_message {
            return Ok(());
        }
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
        let role = match a {
            Action::ExportLongPng | Action::PreviewGuide => Command::Primary,
            Action::DeleteStep => Command::Destructive,
            _ if active => Command::Active,
            _ => Command::Standard,
        };
        let fg = self.action_face(r, role, chrome_skin::interaction(enabled, hot, down), focus);
        self.action_label(
            r,
            a,
            caption(a, active),
            fg,
            active,
            role == Command::Primary,
        )
    }

    pub(super) unsafe fn action_face(
        &self,
        r: Rect,
        role: Command,
        state: Interaction,
        focus: bool,
    ) -> u32 {
        let style = chrome_skin::command(role, state, focus);
        if let Some((ring, rim)) = style.focus {
            self.tile(inset(r, -3.), ring, rim, 1.);
        }
        self.tile(r, style.fill, style.edge, 1.);
        style.ink
    }
    unsafe fn rows(&self, s: &ReviewState, focus: bool) -> Result<()> {
        let l = s.layout;
        let c = current().colors();
        let _clip = render_frame::Clip::push(&self.rt, &l.list);
        let len = s.doc.steps.len();
        for i in l.visible(len, s.scroll) {
            let step = &s.doc.steps[i];
            let r = l.row(i, s.scroll);
            let selected = i == s.selected;
            let hot = matches!(s.hover,Some(Hit::Row(j)|Hit::Arrow(j,_)) if i==j);
            let dropping = hot && s.press.is_some_and(|p| matches!(p.hit,Hit::Row(j) if j!=i));
            let bg = if selected {
                c.control
            } else if hot {
                c.hot
            } else {
                c.rail
            };
            let (edge, stroke) = if dropping || (focus && selected) {
                (c.accent, 2.)
            } else if selected {
                (c.edge, 1.)
            } else {
                (bg, 0.)
            };
            self.tile(r, bg, edge, stroke);
            if selected {
                self.fill(
                    rect(r.left + 1., r.top + 6., r.left + 4., r.bottom - 6.),
                    c.accent,
                );
            }
            let x = r.left;
            self.label(
                &format!("{:02}", step.number(i)),
                rect(x + 4., r.top, x + 32., r.bottom),
                if selected { c.accent } else { c.muted },
                12.,
                true,
                true,
            )?;
            let mut start = x + 33.;
            if l.rail >= 248. {
                let thumb = rect(start, r.top + 11., start + 55., r.bottom - 11.);
                self.tile(thumb, c.low, c.edge, 1.);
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
                c.text,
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
                c.muted,
                11.5,
                false,
                false,
            )?;
            for (a, b) in l.arrows(i, s.scroll) {
                let hit = Hit::Arrow(i, a);
                let on = s.enabled(hit);
                if s.hover == Some(hit) && on {
                    self.tile(b, c.down, c.edge, 0.);
                }
                draw_icon(
                    &self.rt,
                    &self.brush,
                    a,
                    (b.left + b.right) / 2.,
                    (b.top + b.bottom) / 2.,
                    color(c.text, if on { 0.85 } else { 0.22 }),
                    false,
                );
            }
        }
        if let Some(r) = l.thumb(len, s.scroll) {
            self.tile(
                inset(r, 1.),
                if s.hover == Some(Hit::Thumb) {
                    c.muted
                } else {
                    c.scroll
                },
                c.line,
                0.,
            );
        }
        Ok(())
    }
    unsafe fn preview(&self, s: &ReviewState) -> Result<&'static str> {
        let stage = s.layout.stage;
        let c = current().colors();
        self.tile(stage, c.low, if s.mask { c.accent } else { c.line }, 1.);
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
            let tone = if label == "sop-review-load-failed" {
                Feedback::Danger.ink(current())
            } else {
                c.muted
            };
            self.label(text(label), stage, tone, 14., false, true)?;
            return Ok(label);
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
                self.fill(r, MASK_INK);
            }
            self.brush.SetColor(&color(MARKER_INK, 1.));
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
            c.muted,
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
            if s.mask { c.accent } else { c.muted },
            12.,
            false,
            false,
        )?;
        Ok(hint)
    }
}

fn status(s: &ReviewState, focus: HWND) -> (&'static str, u32) {
    let t = current();
    let c = t.colors();
    if !s.busy() {
        if let Some(Hit::Button(a) | Hit::Arrow(_, a)) = s.hover.filter(|h| s.enabled(*h)) {
            return (a.label_key(), c.text);
        }
    }
    if let Some(k) = s.status {
        let ink = match k {
            "sop-review-failed"
            | "sop-review-field-limit"
            | "sop-review-import-failed"
            | "sop-review-sync-failed"
            | "sop-review-pin-failed"
            | "sop-review-load-failed" => Feedback::Danger.ink(t),
            "sop-review-saved" | "sop-review-pin-ready" => Feedback::Success.ink(t),
            _ => c.text,
        };
        return (k, ink);
    }
    if focus == s.edits[3] {
        return ("sop-review-serial-hint", c.muted);
    }
    if s.mask {
        return ("sop-review-mask-hint", c.accent);
    }
    if focus == s.hwnd {
        if let Focus::Button(a) = s.focus {
            if s.enabled(Hit::Button(a)) {
                return (a.label_key(), c.text);
            }
        }
    }
    if s.step().is_none() {
        return ("sop-review-empty", c.muted);
    }
    ("sop-review-reorder", c.muted)
}
