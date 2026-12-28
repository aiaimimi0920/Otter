//! Pure Direct2D `16x16` DIP vector icons for `Otter.Native.SopReviewWindow`.
use windows::Win32::Graphics::Direct2D::{Common::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ReviewAction {
    Undo,
    Redo,
    Mask,
    ToggleCrop,
    ClearMasks,
    OpenInPin,
    DeepEdit,
    DeleteStep,
    MoveUp,
    MoveDown,
    ExportLongPng,
    ExportInlinePng,
    PreviewInline,
    PreviewGuide,
    ExportMarkdown,
    ExportHtml,
    ExportPrint,
}

impl ReviewAction {
    pub(super) const TOP_BAR: [Self; 6] = [
        Self::ToggleCrop,
        Self::Mask,
        Self::ClearMasks,
        Self::OpenInPin,
        Self::DeepEdit,
        Self::DeleteStep,
    ];
    pub(super) const EXPORTS: [Self; 7] = [
        Self::ExportMarkdown,
        Self::ExportHtml,
        Self::ExportPrint,
        Self::ExportInlinePng,
        Self::PreviewInline,
        Self::ExportLongPng,
        Self::PreviewGuide,
    ];

    pub(super) fn label_key(self) -> &'static str {
        match self {
            Self::Undo => "sop-review-undo",
            Self::Redo => "sop-review-redo",
            Self::Mask => "sop-review-mask",
            Self::ToggleCrop => "sop-review-crop-toggle",
            Self::ClearMasks => "sop-review-clear",
            Self::OpenInPin => "sop-review-open-pin",
            Self::DeepEdit => "sop-review-deep",
            Self::DeleteStep => "sop-review-delete",
            Self::MoveUp => "sop-review-move-up",
            Self::MoveDown => "sop-review-move-down",
            Self::ExportLongPng => "sop-export-long-png",
            Self::ExportInlinePng => "sop-export-inline-png",
            Self::PreviewInline => "sop-preview-inline",
            Self::PreviewGuide => "sop-preview-guide",
            Self::ExportMarkdown => "sop-export-markdown",
            Self::ExportHtml => "sop-export-html",
            Self::ExportPrint => "sop-export-print",
        }
    }
}

pub(super) unsafe fn draw_icon(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    action: ReviewAction,
    cx: f32,
    cy: f32,
    color: D2D1_COLOR_F,
    active: bool,
) {
    brush.SetColor(&color);
    let pt = |dx: f32, dy: f32| D2D_POINT_2F {
        x: cx + dx,
        y: cy + dy,
    };
    match action {
        ReviewAction::Undo | ReviewAction::Redo => {
            let d = if action == ReviewAction::Undo {
                1.0
            } else {
                -1.0
            };
            for (a, b) in [
                ((-2., -6.), (-6., -2.)),
                ((-6., -2.), (-2., 2.)),
                ((-6., -2.), (3., -2.)),
                ((3., -2.), (5., 0.)),
                ((5., 0.), (5., 3.)),
                ((5., 3.), (3., 5.)),
                ((3., 5.), (-1., 5.)),
            ] {
                target.DrawLine(pt(a.0 * d, a.1), pt(b.0 * d, b.1), brush, 1.5, None);
            }
        }
        ReviewAction::Mask => {
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 6.,
                    top: cy - 5.,
                    right: cx + 6.,
                    bottom: cy + 5.,
                },
                brush,
                1.3,
                None,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: cx - 4.,
                    top: cy - 2.,
                    right: cx + 4.,
                    bottom: cy + 2.,
                },
                brush,
            );
        }
        ReviewAction::ToggleCrop => {
            super::sop_capture_icons::crop_icon(target, brush, cx, cy, active)
        }
        ReviewAction::ClearMasks => {
            target.DrawLine(pt(-6., -4.), pt(3., -4.), brush, 1.5, None);
            target.DrawLine(pt(-6., -1.), pt(1., -1.), brush, 1.5, None);
            target.DrawLine(pt(-6., 2.), pt(-1., 2.), brush, 1.5, None);
            target.DrawLine(pt(1., 1.), pt(6., 6.), brush, 1.5, None);
            target.DrawLine(pt(6., 1.), pt(1., 6.), brush, 1.5, None);
        }
        ReviewAction::OpenInPin => {
            for (a, b) in [
                ((1., -6.), (6., -1.)),
                ((2., -5.), (-2., -2.)),
                ((5., -2.), (2., 2.)),
                ((-2., -2.), (-5., -2.)),
                ((2., 2.), (2., 5.)),
                ((-5., -2.), (2., 5.)),
                ((-1.5, 1.5), (-6., 6.)),
            ] {
                target.DrawLine(pt(a.0, a.1), pt(b.0, b.1), brush, 1.5, None);
            }
        }
        ReviewAction::DeepEdit => {
            for (a, b) in [
                ((-5., 5.), (-4., 1.)),
                ((-4., 1.), (3., -6.)),
                ((3., -6.), (6., -3.)),
                ((6., -3.), (-1., 4.)),
                ((-1., 4.), (-5., 5.)),
                ((1., -4.), (4., -1.)),
            ] {
                target.DrawLine(pt(a.0, a.1), pt(b.0, b.1), brush, 1.4, None);
            }
        }
        ReviewAction::ExportInlinePng => {
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 6.,
                    top: cy - 5.,
                    right: cx + 6.,
                    bottom: cy + 5.,
                },
                brush,
                1.3,
                None,
            );
            target.DrawLine(pt(-5.5, 3.), pt(-1., -1.5), brush, 1.4, None);
            target.DrawLine(pt(-1., -1.5), pt(5.5, 4.), brush, 1.4, None);
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: pt(2.5, -2.),
                    radiusX: 1.2,
                    radiusY: 1.2,
                },
                brush,
            );
        }
        ReviewAction::DeleteStep => {
            target.DrawLine(pt(-5.0, -4.0), pt(5.0, -4.0), brush, 1.35, None);
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 3.8,
                    top: cy - 4.0,
                    right: cx + 3.8,
                    bottom: cy + 5.5,
                },
                brush,
                1.3,
                None,
            );
            target.DrawLine(pt(-2.0, -6.0), pt(2.0, -6.0), brush, 1.3, None);
            for dx in [-1.4, 1.4] {
                target.DrawLine(pt(dx, -2.), pt(dx, 3.5), brush, 1.2, None);
            }
        }
        ReviewAction::PreviewInline | ReviewAction::PreviewGuide => {
            let eye = D2D1_ELLIPSE {
                point: pt(0., 0.),
                radiusX: 6.6,
                radiusY: 4.5,
            };
            target.DrawEllipse(&eye, brush, 1.5, None);
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    radiusX: 2.,
                    radiusY: 2.,
                    ..eye
                },
                brush,
            );
        }
        ReviewAction::MoveUp | ReviewAction::MoveDown => {
            let dir = if action == ReviewAction::MoveUp {
                -1.
            } else {
                1.
            };
            let tip = pt(0., dir * 5.);
            target.DrawLine(pt(0., -dir * 5.), tip, brush, 1.4, None);
            for dx in [-4., 4.] {
                target.DrawLine(tip, pt(dx, dir), brush, 1.4, None);
            }
        }
        ReviewAction::ExportLongPng => {
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 4.5,
                    top: cy - 6.0,
                    right: cx + 4.5,
                    bottom: cy + 6.0,
                },
                brush,
                1.3,
                None,
            );
            target.DrawLine(pt(-2.5, -2.0), pt(2.5, -2.0), brush, 1.2, None);
            target.DrawLine(pt(-2.5, 2.0), pt(2.5, 2.0), brush, 1.2, None);
        }
        ReviewAction::ExportMarkdown => {
            target.DrawLine(pt(-5.5, 4.0), pt(-5.5, -4.0), brush, 1.4, None);
            target.DrawLine(pt(-5.5, -4.0), pt(-2.0, 0.5), brush, 1.4, None);
            target.DrawLine(pt(-2.0, 0.5), pt(1.5, -4.0), brush, 1.4, None);
            target.DrawLine(pt(1.5, -4.0), pt(1.5, 4.0), brush, 1.4, None);
            target.DrawLine(pt(4.5, -3.5), pt(4.5, 3.5), brush, 1.4, None);
            for dx in [2., 7.] {
                target.DrawLine(pt(4.5, 3.5), pt(dx, 1.), brush, 1.3, None);
            }
        }
        ReviewAction::ExportHtml => {
            target.DrawLine(pt(-2.5, -4.0), pt(-6.0, 0.0), brush, 1.4, None);
            target.DrawLine(pt(-6.0, 0.0), pt(-2.5, 4.0), brush, 1.4, None);
            target.DrawLine(pt(2.5, -4.0), pt(6.0, 0.0), brush, 1.4, None);
            target.DrawLine(pt(6.0, 0.0), pt(2.5, 4.0), brush, 1.4, None);
            target.DrawLine(pt(-1.5, 5.), pt(1.5, -5.), brush, 1.3, None);
        }
        ReviewAction::ExportPrint => {
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 5.5,
                    top: cy - 2.0,
                    right: cx + 5.5,
                    bottom: cy + 3.5,
                },
                brush,
                1.3,
                None,
            );
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 3.5,
                    top: cy - 5.5,
                    right: cx + 3.5,
                    bottom: cy - 2.0,
                },
                brush,
                1.2,
                None,
            );
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 3.5,
                    top: cy + 1.5,
                    right: cx + 3.5,
                    bottom: cy + 5.5,
                },
                brush,
                1.2,
                None,
            );
        }
    }
}
