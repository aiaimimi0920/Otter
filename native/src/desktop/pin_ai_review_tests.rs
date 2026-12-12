//! Consent tracks a contiguous prefix of the immutable image order. Pages
//! prove coverage independently of the thumbnails shown in the parent form.
use super::*;
use crate::desktop::{workspace_window_fixture, Window};
use windows::{core::w, Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled};

#[test]
fn ordinary_mode_skips_inspection_but_forced_review_rejects_gaps_cancel_and_draft_changes() {
    let consent = Consent::default();
    assert!(consent.check(false, 0, || panic!("ordinary mode")).unwrap());
    assert!(consent.complete(false, 2));
    assert!(!consent.complete(true, 2));
    assert!(!consent.check(true, 1, || panic!("skipped main")).unwrap());
    assert!(!consent.check(true, 0, || Ok(false)).unwrap());
    assert!(consent.check(true, 0, || Ok(true)).unwrap());
    assert!(!consent.complete(true, 2));
    assert!(consent.check(true, 1, || Err(E_FAIL.into())).is_err());
    assert!(!consent.complete(true, 2));
    assert!(consent.check(true, 1, || Ok(true)).unwrap());
    assert!(consent.complete(true, 2));
    consent.declined(1);
    assert!(!consent.complete(true, 2));
    assert!(consent.check(true, 1, || Ok(true)).unwrap());
    consent.reset();
    assert!(!consent.complete(true, 1));
    assert!(!consent.check(true, 1, || Ok(true)).unwrap());
}

#[test]
fn every_source_pixel_including_partial_edges_is_drawn_once_at_native_size_before_approval() {
    let source = Image {
        width: 7,
        height: 5,
        pixels: (0..35u8)
            .flat_map(|i| [i, 80, 120, 255])
            .collect::<Vec<_>>()
            .into(),
    };
    let mut pages = Pages::new(&source, [3, 2]).unwrap();
    assert_eq!(pages.total, 9);
    let mut visits = [0; 35];
    for i in 0..pages.total {
        assert_eq!(pages.index, i);
        assert!(!pages.approved() && !pages.step(true));
        let tile = surface::tile(&source, &pages).unwrap();
        let [x, y] = pages.origin();
        assert_eq!(tile.width, 3.min(7 - x));
        assert_eq!(tile.height, 2.min(5 - y));
        for (n, p) in tile.pixels.chunks_exact(4).enumerate() {
            let offset = (y + n as u32 / tile.width) * 7 + x + n as u32 % tile.width;
            assert_eq!(p, [offset as u8, 80, 120, 255]);
            visits[offset as usize] += 1;
        }
        pages.drawn.set(true);
        if i < 8 {
            assert!(!pages.approved());
            assert!(pages.step(true));
        }
    }
    assert_eq!(visits, [1; 35]);
    assert!(pages.approved());
    assert!(pages.step(false));
    assert!(!pages.approved() && !pages.step(true));
    pages.drawn.set(true);
    assert!(pages.step(true));
    assert!(!pages.approved());
}

#[test]
fn viewer_shows_transmitted_straight_rgb_not_hidden_colors_or_a_faint_alpha_blend() {
    let source = Image {
        width: 3,
        height: 1,
        pixels: vec![93, 88, 43, 0, 0, 1, 0, 1, 32, 64, 128, 128].into(),
    };
    let pages = Pages::new(&source, [64, 64]).unwrap();
    let frame = surface::tile(&source, &pages).unwrap();
    assert_eq!(
        &*frame.pixels,
        &[0, 0, 0, 255, 0, 255, 0, 255, 64, 128, 255, 255]
    );
    assert_eq!(&source.pixels[..4], &[93, 88, 43, 0]);
}

#[test]
fn native_viewer_requires_a_protected_paint_for_each_tile() {
    struct Drive<'a> {
        viewer: Viewer<'a>,
        count: &'a Cell<u32>,
        deadline: Instant,
    }
    impl ui::Panel for Drive<'_> {
        unsafe fn init(&mut self, hwnd: HWND) {
            self.viewer.init(hwnd);
            // A queued command must not skip the first required paint.
            self.viewer.command(hwnd, ui::ACCEPT, 0);
        }
        unsafe fn command(&mut self, hwnd: HWND, id: u16, code: u16) {
            self.viewer.command(hwnd, id, code);
        }
        unsafe fn tick(&mut self, hwnd: HWND) {
            self.viewer.tick(hwnd);
            if Instant::now() >= self.deadline {
                let _ = EndDialog(hwnd, -1);
                return;
            }
            if !self.viewer.unlocked {
                return;
            }
            if !overlay::protected(hwnd)
                || !GetDlgItem(Some(hwnd), ui::ACCEPT.into())
                    .is_ok_and(|h| IsWindowEnabled(h).as_bool())
                || !self
                    .viewer
                    .pages
                    .as_ref()
                    .is_some_and(|p| p.index == self.count.get() && p.drawn.get())
            {
                let _ = EndDialog(hwnd, -1);
                return;
            }
            self.count.set(self.count.get() + 1);
            self.viewer.command(hwnd, ui::ACCEPT, 0);
        }
        unsafe fn draw(&self, item: &DRAWITEMSTRUCT) {
            self.viewer.draw(item);
        }
    }
    workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let parent = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP | WS_VISIBLE,
                32,
                32,
                96,
                72,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let source = Image {
            width: 1441,
            height: 32,
            pixels: [37, 18, 19, 255].repeat(1441 * 32).into(),
        };
        let mut approved = false;
        let count = Cell::new(0);
        let viewer = Viewer {
            source: &source,
            label: "Main",
            current: &|| true,
            approved: &mut approved,
            pages: None,
            tile: None,
            unlocked: false,
            failed: Cell::new(false),
        };
        ui::show(
            parent.0,
            Drive {
                viewer,
                count: &count,
                deadline: Instant::now() + Duration::from_secs(5),
            },
            tr("pin-ai-actual-title"),
            tr("pin-ai-actual-next"),
            &controls(),
        )
        .unwrap();
        assert!(approved && count.get() >= 2);
    });
}
