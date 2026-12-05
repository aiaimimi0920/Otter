//! Three-stage Callout Bubble workflow: (1) drag/click to size text box -> (2) aim/click straight leader or draw freehand brush curve -> (3) inline text typing.
use super::*;
use crate::{
    desktop, editor::DocumentStamp, stroke_style::Color, text_annotation::TextBox,
    viewport::Viewport,
};
use windows::Win32::{
    Graphics::Direct2D::{Common::*, *},
    Graphics::Gdi::InvalidateRect,
    UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
};

#[path = "annotation_callout_tail.rs"]
mod tail_draw;
pub(in crate::desktop) use tail_draw::{draw_inline_frame, tail};

const BOX_DRAG_THRESHOLD_DIP: f32 = 6.0;
const MIN_CALLOUT_WIDTH: f32 = 64.0;
const DEFAULT_CALLOUT_WIDTH: f32 = 180.0;
const CALLOUT_PAD: f32 = 8.0;
const BOX_HIT_PAD_DIP: f32 = 6.0;

enum Phase {
    SizingBox {
        anchor_screen: Point,
        anchor_img: Point,
        cur_img: Point,
        extended: bool,
    },
    AimingLeader {
        drawing: bool,
        stroke_origin: Option<Point>,
    },
}

pub(in crate::desktop) struct Drag {
    phase: Phase,
    box_origin: Point,
    box_w: f32,
    box_h: f32,
    min_h: f32,
    tip: Point,
    curved: bool,
    leader_color: (Color, f32),
    align_h: crate::text_annotation::TextAlignH,
    align_v: crate::text_annotation::TextAlignV,
    font: crate::text_annotation::TextFont,
    style: crate::stroke_style::StrokeStyle,
    stamp: DocumentStamp,
    preview: crate::editor::Stroke,
    path: Option<Vec<Point>>,
}

impl Drag {
    pub(in crate::desktop) unsafe fn paint(
        &self,
        t: &ID2D1RenderTarget,
        b: &ID2D1SolidColorBrush,
        v: Viewport,
        cache: &mut desktop::effect_cache::annotation_cache::Cache,
    ) {
        let prev = b.GetColor();
        let Color(r, g, blue) = self.preview.color;
        b.SetColor(&D2D1_COLOR_F {
            r: r as f32 / 255.,
            g: g as f32 / 255.,
            b: blue as f32 / 255.,
            a: self.preview.paint_alpha.stroke(),
        });
        let _ = desktop::annotation_text::draw_cached(t, b, &self.preview, v, false, cache);
        b.SetColor(&prev);
    }

    fn contains_interactive(&self, p: Point, pad: f32) -> bool {
        p.x >= self.box_origin.x - pad
            && p.x <= self.box_origin.x + self.box_w + pad
            && p.y >= self.box_origin.y - pad
            && p.y <= self.box_origin.y + self.box_h + pad
    }

    fn geometry(&self) -> Option<TextBox> {
        TextBox::new(self.box_w, CALLOUT_PAD)?.with_min_height(self.box_h)
    }

    unsafe fn rebuild_preview(&mut self, with_leader: bool) {
        let Some(geom) = self.geometry() else {
            return;
        };
        let Some(mut text) = TextAnnotation::new(
            crate::ui_text::text("edit-callout-placeholder"),
            self.font.family(),
            self.font.font_size(),
            self.font.bold(),
        ) else {
            return;
        };
        text = text
            .with_geometry(Some(geom))
            .with_alignment(self.align_h, self.align_v);
        if let Some(colored) = text.clone().with_leader_color(Some(self.leader_color)) {
            text = colored;
        }
        if with_leader {
            if let Some(called) = text
                .clone()
                .with_callout(self.tip)
                .and_then(|t| t.with_curve(self.path.as_deref().unwrap_or_default()))
            {
                text = called;
            }
        }
        let Ok(size) = desktop::annotation_text::measure(&text) else {
            return;
        };
        if let Ok(stroke) =
            crate::editor::Stroke::preview_text(self.box_origin, size, text, self.style)
        {
            self.preview = stroke;
        }
    }

    unsafe fn update_box(&mut self, screen: Point, img: Option<Point>) {
        let Phase::SizingBox {
            anchor_screen,
            anchor_img,
            cur_img,
            extended,
        } = &mut self.phase
        else {
            return;
        };
        if (screen.x - anchor_screen.x).hypot(screen.y - anchor_screen.y) >= BOX_DRAG_THRESHOLD_DIP
        {
            *extended = true;
        }
        if let Some(p) = img {
            *cur_img = p;
        }
        if *extended {
            self.box_origin = Point {
                x: anchor_img.x.min(cur_img.x),
                y: anchor_img.y.min(cur_img.y),
            };
            self.box_w = (cur_img.x - anchor_img.x)
                .abs()
                .round()
                .clamp(MIN_CALLOUT_WIDTH, 16384.0);
            self.box_h = (cur_img.y - anchor_img.y).abs().round().max(self.min_h);
        } else {
            self.box_origin = *anchor_img;
            self.box_w = DEFAULT_CALLOUT_WIDTH;
            self.box_h = self.min_h;
        }
        self.rebuild_preview(false);
    }

    unsafe fn update_leader(&mut self, p: Point, pad: f32) {
        let outside = !self.contains_interactive(p, pad);
        let Phase::AimingLeader {
            drawing,
            stroke_origin,
        } = &mut self.phase
        else {
            return;
        };
        if *drawing && self.curved {
            let origin = stroke_origin.unwrap_or(self.tip);
            if let Some(path) = self.path.as_mut() {
                if self.tip != p && (self.tip != origin || !path.is_empty()) {
                    if path.len() == 128 {
                        let remove = (0..path.len())
                            .min_by(|&i, &j| {
                                let cost = |k: usize| {
                                    let a = if k == 0 { origin } else { path[k - 1] };
                                    let b = path[k];
                                    let c = path.get(k + 1).copied().unwrap_or(self.tip);
                                    let len = |u: Point, v: Point| (u.x - v.x).hypot(u.y - v.y);
                                    len(a, b) + len(b, c) - len(a, c)
                                };
                                cost(i).total_cmp(&cost(j))
                            })
                            .unwrap();
                        path.remove(remove);
                    }
                    path.push(self.tip);
                }
            }
        }
        self.tip = p;
        self.rebuild_preview(outside);
    }
}

pub(in crate::desktop) unsafe fn sync_active(hwnd: HWND, s: &State) {
    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return;
    };
    let pad = (BOX_HIT_PAD_DIP / c.viewport.scale.max(0.01)).max(2.0);
    let style = box_style(c.editor.style());
    let leader_color = (
        c.tool_profiles.callout_style.leader_color,
        c.tool_profiles.callout_style.leader_alpha,
    );
    let curved = c.tool_profiles.curved_callout;
    let align_h = c.tool_profiles.text_align_h;
    let align_v = c.tool_profiles.text_align_v;
    let font = c.tool_profiles.text_font.clone();
    let Some(d) = c.callout_drag.as_mut() else {
        return;
    };
    d.style = style;
    d.leader_color = leader_color;
    d.curved = curved;
    d.align_h = align_h;
    d.align_v = align_v;
    d.font = font;
    let show = matches!(d.phase, Phase::AimingLeader { .. }) && !d.contains_interactive(d.tip, pad);
    d.rebuild_preview(show);
    drop(c);
    let _ = InvalidateRect(Some(hwnd), None, false);
}

pub(in crate::desktop) unsafe fn dispatch(
    hwnd: HWND,
    s: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
) -> bool {
    let esc = msg == WM_KEYDOWN && wp.0 == 27;
    let rclick = msg == WM_RBUTTONDOWN;
    if !matches!(
        msg,
        WM_LBUTTONDOWN
            | WM_MOUSEMOVE
            | WM_LBUTTONUP
            | WM_CAPTURECHANGED
            | WM_CANCELMODE
            | WM_KILLFOCUS
    ) && !esc
        && !rclick
    {
        return false;
    }

    if msg == WM_LBUTTONDOWN && s.canvas.borrow().callout_drag.is_none() {
        {
            let c = s.canvas.borrow();
            if c.tool != Tool::Text || !c.tool_profiles.callout || c.crop_mode {
                return false;
            }
        }
        let screen = desktop::procedure::logical_point(hwnd, lp);
        if !desktop::display_edit::prepare_text_at(s, screen) {
            return true;
        }
        let existing = {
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
                eprintln!("native-callout-hit: {err}");
                return true;
            }
            Ok(None) => {}
        }
        {
            let mut c = s.canvas.borrow_mut();
            let Some(anchor_img) = c.image_point(screen, false) else {
                return true;
            };
            let font = c.tool_profiles.text_font.clone();
            let min_h = (font.font_size() * 1.4 + CALLOUT_PAD * 2.0)
                .round()
                .max(36.0);
            let style = box_style(c.editor.style());
            let leader_color = (
                c.tool_profiles.callout_style.leader_color,
                c.tool_profiles.callout_style.leader_alpha,
            );
            let align_h = c.tool_profiles.text_align_h;
            let align_v = c.tool_profiles.text_align_v;
            let Some(geom) = TextBox::new(DEFAULT_CALLOUT_WIDTH, CALLOUT_PAD)
                .and_then(|b| b.with_min_height(min_h))
            else {
                return true;
            };
            let Some(text) = TextAnnotation::new(
                crate::ui_text::text("edit-callout-placeholder"),
                font.family(),
                font.font_size(),
                font.bold(),
            )
            .map(|t| t.with_geometry(Some(geom)).with_alignment(align_h, align_v))
            .and_then(|t| t.with_leader_color(Some(leader_color))) else {
                return true;
            };
            let Ok(size) = desktop::annotation_text::measure(&text) else {
                return true;
            };
            let Ok(preview) = crate::editor::Stroke::preview_text(anchor_img, size, text, style)
            else {
                return true;
            };
            c.callout_drag = Some(Drag {
                phase: Phase::SizingBox {
                    anchor_screen: screen,
                    anchor_img,
                    cur_img: anchor_img,
                    extended: false,
                },
                box_origin: anchor_img,
                box_w: DEFAULT_CALLOUT_WIDTH,
                box_h: min_h,
                min_h,
                tip: anchor_img,
                curved: c.tool_profiles.curved_callout,
                leader_color,
                align_h,
                align_v,
                font,
                style,
                stamp: c.editor.document_stamp(),
                preview,
                path: None,
            });
        }
        SetCapture(hwnd);
        if GetCapture() != hwnd {
            s.canvas.borrow_mut().callout_drag = None;
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return true;
    }

    let Ok(mut c) = s.canvas.try_borrow_mut() else {
        return false;
    };
    if c.callout_drag.is_none() {
        return false;
    }

    let active_press = c.callout_drag.as_ref().is_some_and(|d| {
        matches!(
            d.phase,
            Phase::SizingBox { .. } | Phase::AimingLeader { drawing: true, .. }
        )
    });
    if esc
        || rclick
        || msg == WM_CANCELMODE
        || (matches!(msg, WM_CAPTURECHANGED | WM_KILLFOCUS) && active_press && !s.file_dialog.get())
    {
        c.callout_drag = None;
        drop(c);
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return esc || rclick;
    }

    let screen = desktop::procedure::logical_point(hwnd, lp);
    let img = c.image_point(screen, true);
    let hit_pad = (BOX_HIT_PAD_DIP / c.viewport.scale.max(0.01)).max(2.0);

    if msg == WM_MOUSEMOVE {
        if let Some(d) = c.callout_drag.as_mut() {
            match d.phase {
                Phase::SizingBox { .. } => d.update_box(screen, img),
                Phase::AimingLeader { .. } => {
                    if let Some(p) = img {
                        d.update_leader(p, hit_pad);
                    }
                }
            }
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        return true;
    }

    if msg == WM_LBUTTONDOWN {
        let curved_now = c.tool_profiles.curved_callout;
        if let Some(d) = c.callout_drag.as_mut() {
            if let Phase::AimingLeader { .. } = d.phase {
                let p = img.unwrap_or(d.tip);
                let outside = !d.contains_interactive(p, hit_pad);
                d.curved = curved_now;
                d.tip = p;
                d.path = curved_now.then(Vec::new);
                d.phase = Phase::AimingLeader {
                    drawing: true,
                    stroke_origin: Some(p),
                };
                d.rebuild_preview(outside);
                drop(c);
                SetCapture(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
                return true;
            }
        }
        return false;
    }

    // WM_LBUTTONUP: either finish Stage 1 -> Stage 2, or finish Stage 2 -> Stage 3 (inline typing)
    let transition_to_stage2 = c
        .callout_drag
        .as_ref()
        .is_some_and(|d| matches!(d.phase, Phase::SizingBox { .. }));
    if transition_to_stage2 {
        if let Some(d) = c.callout_drag.as_mut() {
            d.update_box(screen, img);
            d.phase = Phase::AimingLeader {
                drawing: false,
                stroke_origin: None,
            };
        }
        drop(c);
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        return true;
    }

    let armed = c
        .callout_drag
        .as_ref()
        .is_some_and(|d| matches!(d.phase, Phase::AimingLeader { drawing: true, .. }));
    if !armed {
        return true;
    }

    let drag = c.callout_drag.take();
    drop(c);
    let Some(mut drag) = drag else {
        return false;
    };
    let _ = InvalidateRect(Some(hwnd), None, false);
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }

    let pending = {
        let c = s.canvas.borrow();
        if !drag.stamp.matches(&c.editor) || c.tool != Tool::Text || !c.tool_profiles.callout {
            return true;
        }
        let Some(point) = c.image_point(screen, true) else {
            return true;
        };
        let Some(image) = &c.image else {
            return true;
        };
        let pad = (BOX_HIT_PAD_DIP / c.viewport.scale.max(0.01)).max(2.0);
        drag.update_leader(point, pad);
        let Some(geometry) = drag.geometry() else {
            return true;
        };
        let outside = !drag.contains_interactive(point, pad);
        Pending {
            curve: if outside && drag.curved {
                drag.path.unwrap_or_default()
            } else {
                Vec::new()
            },
            tip: outside.then_some(point),
            leader_color: Some(drag.leader_color),
            align_h: drag.align_h,
            align_v: drag.align_v,
            point: drag.box_origin,
            stamp: drag.stamp,
            index: None,
            pixels: image.pixels.clone(),
            text: None,
            geometry: Some(geometry),
            tool: Tool::Text,
            font: drag.font,
            style: drag.style,
        }
    };
    run(hwnd, s, pending);
    true
}

fn box_style(mut style: crate::stroke_style::StrokeStyle) -> crate::stroke_style::StrokeStyle {
    if style.corner_radius() == 0. {
        style = style.with_corner_radius(6.).unwrap();
    }
    style
}
