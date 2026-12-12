//! Inspect only one bounded crop at a time; the result is geometry, not an export.
use super::scan::{Candidate, Kind};
use crate::{
    desktop::{
        image::Image, pin_egress_dialog as ui, pin_print_preview_paint as paint, pin_print_raster,
    },
    ui_text::{self, text as tr},
    viewport::Point,
};
use otter_core::print_page_plan::Rect;
use std::sync::atomic::AtomicBool;
use windows::{
    core::Result,
    Win32::{
        Foundation::*,
        UI::{Controls::DRAWITEMSTRUCT, WindowsAndMessaging::*},
    },
};

const PREV: u16 = 121;
const NEXT: u16 = 122;
const INCLUDE: u16 = 123;
const CATEGORY: u16 = 124;
const INFO: u16 = 125;

struct Review<'a> {
    image: &'a Image,
    lines: &'a [Candidate],
    current: &'a dyn Fn() -> bool,
    required: bool,
    index: usize,
    selected: Vec<bool>,
    preview: Option<Image>,
    choice: &'a mut Vec<(Point, Point)>,
}

pub(super) unsafe fn choose(
    owner: HWND,
    image: &Image,
    lines: &[Candidate],
    required: bool,
    current: &dyn Fn() -> bool,
) -> Result<Vec<(Point, Point)>> {
    let mut choice = vec![];
    let panel = Review {
        image,
        lines,
        required,
        current,
        choice: &mut choice,
        preview: None,
        index: 0,
        selected: vec![true; lines.len()],
    };
    ui::show(
        owner,
        panel,
        tr("ai-sensitive-review"),
        tr("review-mask-apply"),
        &[
            ui::Item::label(CATEGORY, [274, 36, 140, 16], ""),
            ui::Item::button(PREV, [274, 54, 65, 17], tr("review-mask-prev")),
            ui::Item::button(NEXT, [349, 54, 65, 17], tr("review-mask-next")),
            ui::Item::check(INCLUDE, [274, 81, 140, 17], tr("review-mask-include")),
            ui::Item::label(
                INFO,
                [274, 107, 140, 80],
                tr(if required {
                    "review-mask-required"
                } else {
                    "review-mask-help"
                }),
            ),
        ],
    )?;
    Ok(choice)
}

fn protected(hwnd: HWND) -> bool {
    let mut affinity = 0;
    (unsafe { GetWindowDisplayAffinity(hwnd, &mut affinity).is_ok() })
        && affinity == WDA_EXCLUDEFROMCAPTURE.0
}

impl Review<'_> {
    unsafe fn refresh(&mut self, hwnd: HWND) {
        let line = self.lines[self.index];
        let (a, b) = line.area;
        let region = Rect {
            x: a.x as u32,
            y: a.y as u32,
            w: (b.x - a.x) as u32,
            h: (b.y - a.y) as u32,
        };
        // Show the exact proposed rectangle, not unrelated neighboring text.
        let [w, h] = paint::fit([region.w, region.h], [480, 300]);
        self.preview =
            pin_print_raster::sample(self.image, region, w, h, false, &AtomicBool::new(false)).ok();
        ui::redraw(hwnd);
        ui::value(
            hwnd,
            CATEGORY,
            tr(match line.kind {
                Kind::Email => "review-mask-email",
                Kind::Phone => "review-mask-phone",
                Kind::Credential => "review-mask-key",
            }),
        );
        ui::set_checked(hwnd, INCLUDE, self.selected[self.index]);
        ui::enable(hwnd, INCLUDE, !self.required);
        ui::enable(hwnd, PREV, self.index != 0);
        ui::enable(hwnd, NEXT, self.index + 1 < self.lines.len());
        self.status(hwnd);
    }

    unsafe fn status(&self, hwnd: HWND) {
        let count = self.selected.iter().filter(|v| **v).count();
        if self.preview.is_none() {
            ui::value(hwnd, ui::STATUS, tr("review-mask-unavailable"));
        } else {
            ui::value(
                hwnd,
                ui::STATUS,
                &ui_text::format(
                    "review-mask-status",
                    &[
                        ("index", (self.index + 1).to_string().into()),
                        ("total", self.lines.len().to_string().into()),
                        ("selected", count.to_string().into()),
                    ],
                ),
            );
        }
        ui::enable(hwnd, ui::ACCEPT, self.preview.is_some() && count > 0);
    }
}

impl ui::Panel for Review<'_> {
    unsafe fn init(&mut self, hwnd: HWND) {
        if !protected(hwnd) || !(self.current)() {
            let _ = EndDialog(hwnd, -1);
            return;
        }
        self.refresh(hwnd);
    }
    unsafe fn tick(&mut self, hwnd: HWND) {
        if !protected(hwnd) || !(self.current)() {
            let _ = EndDialog(hwnd, -1);
        }
    }
    unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
        paint::thumbnail(item, self.preview.as_ref());
    }
    unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
        if code != BN_CLICKED as u16 || !protected(hwnd) || !(self.current)() {
            return;
        }
        match id {
            PREV if self.index > 0 => self.index -= 1,
            NEXT if self.index + 1 < self.lines.len() => self.index += 1,
            INCLUDE if !self.required => {
                self.selected[self.index] = ui::checked(hwnd, INCLUDE);
                self.status(hwnd);
                return;
            }
            ui::ACCEPT if self.preview.is_some() => {
                let approved = self
                    .lines
                    .iter()
                    .zip(&self.selected)
                    .filter(|(_, chosen)| **chosen)
                    .map(|(line, _)| line.area)
                    .collect::<Vec<_>>();
                if !approved.is_empty() && EndDialog(hwnd, IDCANCEL.0 as isize).is_ok() {
                    *self.choice = approved;
                }
                return;
            }
            _ => return,
        }
        self.refresh(hwnd);
    }
}
