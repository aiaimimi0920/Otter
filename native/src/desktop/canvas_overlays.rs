//! Transient interaction-gizmo and HUD overlays painted above committed canvas content.
use super::*;
use crate::desktop;

#[derive(Clone, Copy)]
pub(super) struct Handles {
    pub rotation: Option<Point>,
    pub scale: Option<Point>,
    pub opacity: Option<Point>,
    pub opacity_level: f32,
    pub layer_bounds: Option<crate::group_bounds::Bounds>,
}

pub(super) struct OverlayRefs<'a> {
    pub editor: &'a Editor,
    pub image: Option<&'a Image>,
    pub viewport: Viewport,
    pub show_lock_marks: bool,
    pub formula_pending: bool,
    pub source_link_color: Option<u32>,
    pub marquee: Option<&'a desktop::marquee::Marquee>,
    pub crop_mode: bool,
    pub crop_drag: Option<&'a desktop::crop_input::Drag>,
    pub crop_strip_mode: desktop::edit_properties::crop::Mode,
    pub erase_gesture: Option<&'a crate::erase_job::Request>,
    pub inpaint_draft: Option<&'a desktop::inpaint_job::Draft>,
    pub inpaint_hover: Option<(Point, f32)>,
    pub live_pin: bool,
    pub inline_callout: Option<&'a crate::editor::Stroke>,
    pub callout_drag: Option<&'a desktop::text_input::callout::Drag>,
    pub text_box_drag: Option<&'a desktop::text_input::box_drag::Drag>,
    pub ruler: &'a desktop::pixel_ruler_hud::Hud,
    pub pixel_hover: &'a desktop::pin_pixel_hover::Hud,
}

macro_rules! from_canvas {
    ($c:expr, $hover:expr) => {
        overlays::OverlayRefs {
            editor: &$c.editor,
            image: $c.image.as_ref(),
            viewport: $c.viewport,
            show_lock_marks: $c.show_lock_marks,
            formula_pending: $c.formula_pending,
            source_link_color: $c.source_link_color,
            marquee: $c.marquee.as_ref(),
            crop_mode: $c.crop_mode,
            crop_drag: $c.crop_drag.as_ref(),
            crop_strip_mode: $c.crop_strip.mode,
            erase_gesture: $c.erase_gesture.as_ref(),
            inpaint_draft: $c.inpaint_draft.as_ref(),
            inpaint_hover: $hover,
            live_pin: $c.live_pin,
            inline_callout: $c.inline_callout.as_ref(),
            callout_drag: $c.callout_drag.as_ref(),
            text_box_drag: $c.text_box_drag.as_ref(),
            ruler: &$c.ruler,
            pixel_hover: &$c.pixel_hover,
        }
    };
}
pub(super) use from_canvas;

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn paint_interaction_overlays(
    refs: OverlayRefs<'_>,
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    annotations_cache: &mut desktop::effect_cache::annotation_cache::Cache,
    handles: Handles,
    size: D2D_SIZE_U,
    dpi: u32,
    lower_pass: bool,
    animation: Option<&desktop::pin_anim_hud_paint::Hud>,
) -> Result<()> {
    desktop::pin_layer_canvas_drag::draw_layer_outline(
        target,
        brush,
        handles.layer_bounds,
        refs.viewport,
    );
    desktop::rotation_handle::draw(target, brush, handles.rotation);
    if refs.show_lock_marks && !lower_pass {
        desktop::group_lock::pin::marks(target, brush);
    }
    if let Some(rgb) = refs.source_link_color.filter(|_| !lower_pass) {
        draw_source_link_marks(target, brush, rgb);
    }
    if refs.formula_pending && !lower_pass {
        // A quiet, overlay-only activity marker. No timer, new window or image mutation.
        let w = target.GetSize().width;
        let half = (w * 0.28).min(90.);
        let before = brush.GetColor();
        brush.SetColor(&D2D1_COLOR_F {
            r: 0.19,
            g: 0.67,
            b: 1.,
            a: 1.,
        });
        target.FillRectangle(
            &D2D_RECT_F {
                left: w * 0.5 - half,
                right: w * 0.5 + half,
                top: 2.,
                bottom: 4.5,
            },
            brush,
        );
        brush.SetColor(&before);
    }
    desktop::marquee::draw(target, brush, refs.marquee, refs.viewport);
    let visible = refs.editor.annotation_frame().or_else(|| {
        refs.image.map(|img| crate::crop_geometry::Rect {
            x: 0.0,
            y: 0.0,
            width: img.width as f64,
            height: img.height as f64,
        })
    });
    desktop::crop_input::draw(
        target,
        brush,
        refs.crop_mode,
        refs.crop_drag,
        refs.crop_strip_mode,
        visible,
        refs.viewport,
    );
    desktop::scale_handle::draw(target, brush, handles.scale);
    desktop::opacity_handle::draw(target, brush, handles.opacity, handles.opacity_level)?;
    desktop::erase_gesture::draw_cursor(target, brush, refs.erase_gesture, refs.viewport);
    if !lower_pass && (refs.inpaint_draft.is_some() || refs.inpaint_hover.is_some()) {
        desktop::annotation_inpaint::draw_draft(
            target,
            brush,
            refs.inpaint_draft,
            refs.inpaint_hover,
            refs.viewport,
            visible,
        )?;
    }
    if refs.live_pin {
        desktop::live_pin_document::draw(target, brush, size, dpi);
    }
    if !lower_pass {
        if let Some(stroke) = refs.inline_callout {
            desktop::text_input::callout::draw_inline_frame(target, brush, stroke, refs.viewport)?;
        }
        if let Some(drag) = refs.callout_drag {
            drag.paint(target, brush, refs.viewport, annotations_cache);
        }
        if let Some(drag) = refs.text_box_drag {
            drag.paint(target, brush, refs.viewport);
        }
        refs.ruler.paint(target, brush, refs.viewport)?;
        refs.pixel_hover.paint(target)?;
        if let Some(hud) = animation {
            desktop::pin_anim_hud_paint::paint(hud, target, brush)?;
        }
    }
    Ok(())
}

/// Display-only protective color frame and top-right chain badge on Source Pins; never exported or propagated into downstream link bitmaps.
unsafe fn draw_source_link_marks(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    rgb: u32,
) {
    let size = target.GetSize();
    if size.width < 16.0 || size.height < 16.0 {
        return;
    }
    let color = |hex: u32, a: f32| D2D1_COLOR_F {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a,
    };
    let before = brush.GetColor();
    brush.SetColor(&color(0x090c11, 0.55));
    target.DrawRectangle(
        &D2D_RECT_F {
            left: 2.5,
            top: 2.5,
            right: size.width - 2.5,
            bottom: size.height - 2.5,
        },
        brush,
        1.2,
        None,
    );
    brush.SetColor(&color(rgb, 0.94));
    target.DrawRectangle(
        &D2D_RECT_F {
            left: 1.0,
            top: 1.0,
            right: size.width - 1.0,
            bottom: size.height - 1.0,
        },
        brush,
        2.0,
        None,
    );
    if size.width >= 36.0 && size.height >= 28.0 {
        let badge = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: size.width - 25.0,
                top: 5.0,
                right: size.width - 5.0,
                bottom: 19.0,
            },
            radiusX: 4.0,
            radiusY: 4.0,
        };
        brush.SetColor(&color(0x090c11, 0.88));
        target.FillRoundedRectangle(&badge, brush);
        brush.SetColor(&color(rgb, 0.95));
        target.DrawRoundedRectangle(&badge, brush, 1.15, None);
        let (cx, cy) = (size.width - 15.0, 12.0);
        for (dx, dy) in [(-2.2, 1.2), (2.2, -1.2)] {
            target.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: cx + dx - 2.7,
                        top: cy + dy - 1.8,
                        right: cx + dx + 2.7,
                        bottom: cy + dy + 1.8,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                },
                brush,
                1.2,
                None,
            );
        }
        target.DrawLine(
            D2D_POINT_2F {
                x: cx - 1.6,
                y: cy + 0.9,
            },
            D2D_POINT_2F {
                x: cx + 1.6,
                y: cy - 0.9,
            },
            brush,
            1.3,
            None,
        );
    }
    brush.SetColor(&before);
}
