//! Low-resolution physical-sheet offscreen rendering and preview guide overlay.
use super::{image::Image, modal_shell, pin_print_raster};
use otter_core::print_page_plan::{Device, Plan, Rect};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    CreatePen, DeleteObject, IntersectClipRect, Polyline, RestoreDC, SaveDC, SelectObject,
    SetBkMode, BACKGROUND_MODE, HDC, PS_DOT, TRANSPARENT,
};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;

pub(super) struct Sheets {
    pub device: Device,
    pub plan: Plan,
    pub first: usize,
    pub smart: bool,
    previews: Vec<Image>,
}

impl Sheets {
    pub(super) fn new(
        device: Device,
        plan: Plan,
        first: usize,
        smart: bool,
        previews: Vec<Image>,
    ) -> Self {
        Self {
            device,
            plan,
            first,
            smart,
            previews,
        }
    }

    pub(super) unsafe fn draw(&self, item: &DRAWITEMSTRUCT, when: &str) {
        let rc = item.rcItem;
        let _ = neuro_mini_ui::paint_batch::control(item.hDC, rc, |dc| {
            // The desk and outlines follow the shell. Paper, guides and page rasters do not.
            let colors = modal_shell::theme(item.hwndItem).map(|t| t.colors());
            modal_shell::aa::fill(dc, rc, colors.map_or(modal_shell::BG_CARD, |c| c.low));
            let columns = if self.plan.pages.len() > 1 { 2 } else { 1 };
            let slot = (rc.right - rc.left).max(1) / columns;
            let [w, h] = fit(
                self.device.paper,
                [
                    (slot - 12).max(1) as u32,
                    (rc.bottom - rc.top - 16).max(1) as u32,
                ],
            );
            for (i, preview) in self.previews.iter().enumerate() {
                let x = (rc.left + i as i32 * slot + (slot - w as i32) / 2).max(0) as u32;
                let y = (rc.top + (rc.bottom - rc.top - h as i32) / 2).max(0) as u32;
                let sheet = Rect { x, y, w, h };
                let paper_rc = winrect(sheet);
                modal_shell::aa::fill(
                    dc,
                    RECT {
                        left: paper_rc.left - 1,
                        top: paper_rc.top - 1,
                        right: paper_rc.right + 1,
                        bottom: paper_rc.bottom + 1,
                    },
                    colors.map_or(modal_shell::BORDER_FIELD, |c| c.edge),
                );
                modal_shell::aa::fill(dc, paper_rc, 0xfafbfc);
                let saved = SaveDC(dc);
                let _ = IntersectClipRect(
                    dc,
                    sheet.x as i32,
                    sheet.y as i32,
                    (sheet.x + sheet.w) as i32,
                    (sheet.y + sheet.h) as i32,
                );
                let convert = |r| map(sheet, self.device.paper, r);
                let idx = self.first + i;
                let target = convert(self.plan.pages[idx].target);
                let label = format!("{} / {} · {when}", idx + 1, self.plan.pages.len());
                let footer = self.plan.footer.map(|r| (convert(r), label.as_str()));
                let footer_dpi = footer.map_or(80, |(r, _)| r.h.saturating_mul(7).clamp(48, 80));
                let draw = pin_print_raster::render_page_to_dc(
                    dc,
                    preview,
                    target,
                    footer,
                    [0, 0],
                    footer_dpi,
                );
                if draw.is_ok() {
                    guides(
                        dc,
                        winrect(convert(self.plan.content)),
                        target,
                        self.smart && idx + 1 < self.plan.pages.len(),
                    );
                }
                if saved != 0 {
                    let _ = RestoreDC(dc, saved);
                }
                draw?;
            }
            Ok(())
        });
    }
}

pub(super) fn fit([w, h]: [u32; 2], [max_w, max_h]: [u32; 2]) -> [u32; 2] {
    let s = (f64::from(max_w) / f64::from(w)).min(f64::from(max_h) / f64::from(h));
    [
        (f64::from(w) * s).round().max(1.) as u32,
        (f64::from(h) * s).round().max(1.) as u32,
    ]
}

pub(super) unsafe fn thumbnail(item: &DRAWITEMSTRUCT, image: Option<&Image>) {
    let rc = item.rcItem;
    let _ = neuro_mini_ui::paint_batch::control(item.hDC, rc, |dc| {
        let desk =
            modal_shell::theme(item.hwndItem).map_or(modal_shell::BG_CARD, |t| t.colors().low);
        modal_shell::aa::fill(dc, rc, desk);
        if let Some(im) = image {
            let [w, h] = fit(
                [im.width, im.height],
                [
                    (rc.right - rc.left - 10).max(1) as u32,
                    (rc.bottom - rc.top - 10).max(1) as u32,
                ],
            );
            pin_print_raster::render_page_to_dc(
                dc,
                im,
                Rect {
                    x: ((rc.left + rc.right - w as i32) / 2).max(0) as u32,
                    y: ((rc.top + rc.bottom - h as i32) / 2).max(0) as u32,
                    w,
                    h,
                },
                None,
                [0; 2],
                96,
            )?;
        }
        Ok(())
    });
}

fn map(sheet: Rect, paper: [u32; 2], r: Rect) -> Rect {
    let axis =
        |v, extent, physical| (u64::from(v) * u64::from(extent) / u64::from(physical)) as u32;
    let x = axis(r.x, sheet.w, paper[0]);
    let y = axis(r.y, sheet.h, paper[1]);
    Rect {
        x: sheet.x + x,
        y: sheet.y + y,
        w: (axis(r.x + r.w, sheet.w, paper[0]) - x).max(1),
        h: (axis(r.y + r.h, sheet.h, paper[1]) - y).max(1),
    }
}

fn winrect(r: Rect) -> RECT {
    RECT {
        left: r.x as i32,
        top: r.y as i32,
        right: (r.x + r.w) as i32,
        bottom: (r.y + r.h) as i32,
    }
}

unsafe fn guides(dc: HDC, r: RECT, target: Rect, cut: bool) {
    let pen = CreatePen(PS_DOT, 1, modal_shell::bgr(0x89929b));
    if !pen.is_invalid() {
        let old = SelectObject(dc, pen.into());
        if !old.is_invalid() {
            let mode = SetBkMode(dc, TRANSPARENT);
            let points = [
                windows::Win32::Foundation::POINT {
                    x: r.left,
                    y: r.top,
                },
                windows::Win32::Foundation::POINT {
                    x: r.right,
                    y: r.top,
                },
                windows::Win32::Foundation::POINT {
                    x: r.right,
                    y: r.bottom,
                },
                windows::Win32::Foundation::POINT {
                    x: r.left,
                    y: r.bottom,
                },
                windows::Win32::Foundation::POINT {
                    x: r.left,
                    y: r.top,
                },
            ];
            let _ = Polyline(dc, &points);
            SetBkMode(dc, BACKGROUND_MODE(mode as u32));
            SelectObject(dc, old);
        }
        let _ = DeleteObject(pen.into());
    }
    if cut {
        let edge = (target.y + target.h) as i32;
        modal_shell::aa::fill(
            dc,
            RECT {
                top: edge - 1,
                bottom: edge,
                ..r
            },
            0x137b38,
        );
    }
}
