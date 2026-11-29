//! Offline handoff prototype. No selector, capture API, file, clipboard, or
//! hotkey. The only frame supplier in this module constructs a synthetic tile.
use super::*;
use crate::{
    desktop::{display_composition, document_window::DocumentWindow, image::Image},
    editor::Editor,
    viewport::Point,
};
use std::sync::atomic::AtomicBool;

struct Sheet {
    screen: RECT,
    dpi: u32,
    vectors: Editor,
}
impl Sheet {
    fn freeze(board: &Board, dpi: u32) -> Option<Self> {
        let ink = board.ink.borrow();
        if board.closed.get()
            || board.pass.get().is_some()
            || dpi == 0
            || ink.editor.draft().is_some()
        {
            return None;
        }
        Some(Self {
            screen: board.bounds,
            dpi,
            vectors: ink.editor.export_overlay_snapshot(),
        })
    }
    fn flatten(
        mut self,
        confirmed: Option<RECT>,
        current: (RECT, u32),
        tile: impl FnOnce(RECT) -> Image,
    ) -> Option<Image> {
        let r = confirmed?;
        if current != (self.screen, self.dpi)
            || r.left < self.screen.left
            || r.top < self.screen.top
            || r.right > self.screen.right
            || r.bottom > self.screen.bottom
        {
            return None;
        }
        let w = u32::try_from(r.right.checked_sub(r.left)?).ok()?;
        let h = u32::try_from(r.bottom.checked_sub(r.top)?).ok()?;
        let bytes = crate::viewport::checked_image_bytes(w, h)?;
        // WM_* client points and the screen RECT are physical pixels. DPI
        // changes invalidate the handoff; applying another scale shifts ink.
        let offset = Point {
            x: self.screen.left.checked_sub(r.left)? as f32,
            y: self.screen.top.checked_sub(r.top)? as f32,
        };
        for i in 0..self.vectors.elements().len() {
            self.vectors.translate(i, offset).ok()?;
        }
        let frame = tile(r);
        if (frame.width, frame.height, frame.pixels.len()) != (w, h, bytes) {
            return None;
        }
        display_composition::compose(&frame, &self.vectors, &AtomicBool::new(false)).ok()
    }
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn tile(w: u32, h: u32) -> Image {
    Image {
        width: w,
        height: h,
        pixels: [19, 33, 61, 255].repeat((w * h) as usize).into(),
    }
}
#[test]
fn cancelled_stale_or_outside_sheet_never_requests_a_tile() {
    let bounds = rect(-144, 32, 128, 96);
    let b = Board::new(bounds);
    let valid = rect(-120, 44, 30, 24);
    for (selection, current) in [
        (None, (bounds, 120)),
        (Some(valid), (bounds, 144)),
        (Some(valid), (rect(-143, 32, 128, 96), 120)),
        (Some(rect(-145, 44, 30, 24)), (bounds, 120)),
        (Some(rect(-30, 44, 30, 24)), (bounds, 120)),
        (Some(rect(-120, 44, 0, 8)), (bounds, 120)),
    ] {
        assert!(Sheet::freeze(&b, 120)
            .unwrap()
            .flatten(selection, current, |_| panic!("unauthorized tile request"))
            .is_none());
    }
    assert!(Sheet::freeze(&b, 120)
        .unwrap()
        .flatten(Some(valid), (bounds, 120), |_| tile(128, 96))
        .is_none());
}
#[test]
fn released_sheet_vectors_clip_into_independent_synthetic_pin_at_fractional_dpi() {
    with_private_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let baseline = Lease::used_for_test();
        for (generation, dpi) in [96, 120, 144].into_iter().enumerate() {
            let px = |dip: i32| dip * dpi as i32 / 96;
            let bounds = rect(-320, -100, px(128), px(96));
            let board = Board::new(bounds);
            let h = open(&board);
            let p = |x, y| Point {
                x: px(x) as f32,
                y: px(y) as f32,
            };
            let mut ink = board.ink.borrow_mut();
            ink.select(toolbar::Action::Rect);
            ink.input(WM_LBUTTONDOWN, p(8, 16)).unwrap();
            drop(ink);
            assert!(Sheet::freeze(&board, dpi).is_none(), "unfinished gesture");
            board
                .ink
                .borrow_mut()
                .input(WM_LBUTTONUP, p(40, 36))
                .unwrap();
            let sheet = Sheet::freeze(&board, dpi).unwrap();
            let target = geometry::Target {
                display: 17,
                bounds: board.bounds,
                dpi,
                generation: generation as u64 + 1,
            };
            board.end(h);
            completed(h, &board, baseline);
            let selection = rect(bounds.left + px(24), bounds.top + px(8), px(40), px(40));
            let frame = sheet
                .flatten(
                    geometry::tests::confirmed_tile(target, selection),
                    (bounds, dpi),
                    |r| {
                        assert_eq!(r, selection);
                        tile(px(40) as u32, px(40) as u32)
                    },
                )
                .unwrap();
            assert_eq!((frame.width, frame.height), (px(40) as u32, px(40) as u32));
            let pin = DocumentWindow::create(
                crate::desktop::workspace_window_fixture::register(),
                State::new(Some(frame), true).unwrap(),
                false,
            )
            .unwrap();
            let c = pin.state.canvas.borrow();
            assert!(c.pinned && !c.editor.has_edit_state());
            let im = c.image.as_ref().unwrap();
            let at = |x: i32, y: i32| {
                let i = 4 * (y as usize * im.width as usize + x as usize);
                &im.pixels[i..i + 4]
            };
            // Top edge crosses the selection's left boundary. The right edge
            // lands 16 DIP into the tile. No toolbar/laser or vector sidecar.
            assert_ne!(at(0, px(16) - px(8)), [19, 33, 61, 255]);
            assert_ne!(at(px(40) - px(24), px(16)), [19, 33, 61, 255]);
            assert_eq!(at(px(36), px(36)), [19, 33, 61, 255]);
            drop(c);
            drop(pin);
        }
    })
}
