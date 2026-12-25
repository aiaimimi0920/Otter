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
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 5.5,
                    top: cy - 4.5,
                    right: cx + 5.5,
                    bottom: cy + 4.5,
                },
                brush,
                1.35,
                None,
            );
            target.FillRectangle(
                &D2D_RECT_F {
                    left: cx - 2.5,
                    top: cy - 2.0,
                    right: cx + 2.5,
                    bottom: cy + 2.0,
                },
                brush,
            );
        }
        ReviewAction::ClearMasks => {
            target.DrawLine(pt(-6.0, -5.0), pt(-3.0, -5.0), brush, 1.4, None);
            target.DrawLine(pt(-6.0, -5.0), pt(-6.0, -2.0), brush, 1.4, None);
            target.DrawLine(pt(6.0, 5.0), pt(3.0, 5.0), brush, 1.4, None);
            target.DrawLine(pt(6.0, 5.0), pt(6.0, 2.0), brush, 1.4, None);
            target.FillRectangle(
                &D2D_RECT_F {
                    left: cx - 5.0,
                    top: cy - 2.0,
                    right: cx + 5.0,
                    bottom: cy + 2.0,
                },
                brush,
            );
        }
        ReviewAction::OpenInPin => {
            target.DrawRectangle(
                &D2D_RECT_F {
                    left: cx - 5.5,
                    top: cy - 4.5,
                    right: cx + 5.5,
                    bottom: cy + 4.5,
                },
                brush,
                1.3,
                None,
            );
            target.DrawLine(pt(-1.0, 1.0), pt(4.5, -4.5), brush, 1.4, None);
            target.DrawLine(pt(1.5, -4.5), pt(4.5, -4.5), brush, 1.4, None);
            target.DrawLine(pt(4.5, -4.5), pt(4.5, -1.5), brush, 1.4, None);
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
            target.DrawLine(pt(-4., 2.), pt(4., 2.), brush, 1.5, None);
            target.DrawLine(pt(-4., -1.), pt(0., -1.), brush, 1.5, None);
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
        }
        ReviewAction::PreviewInline | ReviewAction::PreviewGuide | ReviewAction::MoveUp => {
            target.DrawLine(pt(-4.0, 2.0), pt(0.0, -2.5), brush, 1.5, None);
            target.DrawLine(pt(0.0, -2.5), pt(4.0, 2.0), brush, 1.5, None);
        }
        ReviewAction::MoveDown => {
            target.DrawLine(pt(-4.0, -2.0), pt(0.0, 2.5), brush, 1.5, None);
            target.DrawLine(pt(0.0, 2.5), pt(4.0, -2.0), brush, 1.5, None);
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
        }
        ReviewAction::ExportHtml => {
            target.DrawLine(pt(-2.5, -4.0), pt(-6.0, 0.0), brush, 1.4, None);
            target.DrawLine(pt(-6.0, 0.0), pt(-2.5, 4.0), brush, 1.4, None);
            target.DrawLine(pt(2.5, -4.0), pt(6.0, 0.0), brush, 1.4, None);
            target.DrawLine(pt(6.0, 0.0), pt(2.5, 4.0), brush, 1.4, None);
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
