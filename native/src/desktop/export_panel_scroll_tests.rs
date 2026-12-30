//! DPI, work area and content bounds are independent of the current export options.
use super::super::{beautify, preference, prepare, procedure, template, Source};
use super::*;
use crate::desktop::{modal_bitmap_fixture, Window};
use windows::core::w;

#[test]
fn export_save_dialog_fixed_size_fits_work_area_at_96_and_144_dpi() {
    let work = RECT {
        left: -1920,
        top: -80,
        right: 0,
        bottom: 920,
    };
    let anchor = RECT {
        left: -130,
        top: 810,
        right: 0,
        bottom: 920,
    };
    for (dpi, w, h) in [(96, 704, 510), (144, 1056, 765), (240, 1760, 1000)] {
        let r = frame(anchor, work, dpi, true);
        assert_eq!((r.right - r.left, r.bottom - r.top), (w, h), "{dpi} DPI");
        assert_eq!((r.right, r.bottom), (work.right, work.bottom), "{dpi} DPI");
    }
    let base = layout::compute(Default::default());
    assert_eq!(base.max_scroll, 0);
    for zoom_height in [0, 40, 58] {
        for lossy in [false, true] {
            let expanded = layout::compute(layout::LayoutFlags {
                zoom_height,
                lossy,
                beautify: true,
                custom_bg: true,
                long: true,
                lsb_hint: lossy,
            });
            assert_eq!(expanded.cards[3], base.cards[3]);
            assert_eq!(expanded.footer_y, base.footer_y);
            assert!(expanded.max_scroll > 0);
            assert_eq!(
                expanded.dest_y + layout::DEST_H,
                base.footer_y - layout::BODY_GAP
            );
        }
    }
}

unsafe fn rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    GetWindowRect(h, &mut r).unwrap();
    r
}

unsafe fn wheel(h: HWND, x: i32, y: i32, delta: i16) {
    let mut p = POINT { x, y };
    ClientToScreen(h, &mut p).ok().unwrap();
    SendMessageW(
        h,
        WM_MOUSEWHEEL,
        Some(WPARAM((delta as u16 as usize) << 16)),
        Some(LPARAM(
            (p.x as u16 as isize) | ((p.y as u16 as isize) << 16),
        )),
    );
}

#[test]
fn export_save_dialog_scroll_clips_hwnds_reveals_focus_and_resets_split_overwrite() {
    use layout::*;
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let owner = Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("export viewport"),
                WS_POPUP,
                0,
                0,
                16,
                16,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let source = Source {
            image: crate::desktop::image::Image {
                width: 8,
                height: 8,
                pixels: vec![255; 8 * 8 * 4].into(),
            },
            editor: Default::default(),
            style: Default::default(),
            opacity: 1.0,
        };
        let pref = preference::Preference::load(None).unwrap();
        let mut panel = prepare(
            owner.0,
            source,
            "Otter_viewport".into(),
            std::env::temp_dir(),
            &pref,
            || None,
            None,
            None,
        )
        .unwrap();
        // Include the native split combo without allocating a large image for a layout test.
        panel.long = true;
        // Start with the 16:9 beautify draft expanded before any click or wheel tick.
        panel.beautify.enabled = true;
        panel.beautify.ratio = beautify::RATIOS[1].0;
        panel.beautify.background = 2;
        panel.beautify.radius = 65;
        panel.beautify.request(&mut panel.preview).unwrap();
        let draft = std::cell::UnsafeCell::new(panel);
        let tpl = template::template(true, true);
        let dialog = Window(
            CreateDialogIndirectParamW(
                None,
                tpl.as_ptr().cast(),
                Some(owner.0),
                Some(procedure),
                LPARAM(draft.get() as isize),
            )
            .unwrap(),
        );
        let h = dialog.0;
        let _ = ShowWindow(h, SW_SHOWNORMAL);
        let ctl = |id| GetDlgItem(Some(h), id).unwrap();
        let click = |id| SendMessageW(ctl(id), BM_CLICK, None, None);
        let fixed = || {
            [
                rect(h),
                rect(ctl(PREVIEW_ID)),
                rect(ctl(FILE_EDIT_ID)),
                rect(ctl(DIR_EDIT_ID)),
                rect(ctl(BROWSE_ID)),
                rect(ctl(PREVIEW_EXTENT)),
                rect(ctl(OVERWRITE_ID)),
                rect(ctl(IDOK.0)),
            ]
        };
        let initial = fixed();
        let check_rows = || {
            let view = &(*draft.get()).viewport;
            let outer = rect(h);
            let dy = view.px(view.offset);
            let mut outside = 0;
            for row in &view.rows {
                let r = rect(row.hwnd);
                let y = row.bounds.top - dy;
                if y >= view.body.bottom || row.bounds.bottom - dy <= view.body.top {
                    outside += 1;
                    assert!(
                        r.bottom <= outer.top || r.top >= outer.bottom,
                        "offscreen control {} overlaps dialog: {r:?} in {outer:?}",
                        GetDlgCtrlID(row.hwnd)
                    );
                } else {
                    assert_eq!(
                        r.top,
                        outer.top + y,
                        "row did not return to its logical position"
                    );
                }
            }
            assert!(outside > 0);
        };
        check_rows();
        SendMessageW(h, REFIT, None, None);
        check_rows();
        modal_bitmap_fixture::print(h, "export-expanded-first-frame");
        for expanded in [false, true, false, true] {
            click(beautify::TOGGLE);
            assert_eq!(fixed(), initial);
            assert_eq!(IsWindowVisible(ctl(beautify::BG_BASE)).as_bool(), expanded);
        }
        let v = (*draft.get()).viewport.body;
        let file = ctl(FILE_EDIT_ID);
        let top = rect(file).top;
        assert!(top >= rect(h).top + v.bottom);
        let (size, before) = modal_bitmap_fixture::client_rgb(h);
        wheel(h, size.right - 40, v.top + 20, -120);
        assert_eq!(
            rect(file).top,
            top,
            "preview wheel must not scroll the left column"
        );
        assert!(!(*draft.get()).viewport.needs_refit(h).unwrap());
        let prior = (*draft.get()).viewport.presented;
        let step = 22.min((*draft.get()).viewport.limit);
        for (i, (delta, expected)) in [(-120, step), (120, 0), (-120, step)]
            .into_iter()
            .enumerate()
        {
            wheel(h, v.left + 10, v.top + 20, delta);
            let view = &(*draft.get()).viewport;
            assert_eq!(
                view.offset, expected,
                "notch must settle without timer frames"
            );
            assert_eq!(view.presented, prior + i + 1, "one atomic frame per notch");
            assert_eq!(fixed(), initial);
            check_rows();
        }
        assert_eq!(rect(file).top, top);
        check_rows();
        let (_, after) = modal_bitmap_fixture::client_rgb(h);
        assert!(before != after);
        // Compare the offscreen scroll compositor to a freshly printed dialog,
        // not just the final HWND rectangles: missing siblings can leave clean bounds.
        let frame = (*draft.get()).viewport.compose(h).unwrap();
        let w = (v.right - v.left) as usize;
        let mut bgra = vec![0; w * (v.bottom - v.top) as usize * 4];
        frame.copy_into(&mut bgra).unwrap();
        let mut diff = 0;
        for (i, pixel) in bgra.chunks_exact(4).enumerate() {
            let off =
                ((v.top as usize + i / w) * size.right as usize + v.left as usize + i % w) * 3;
            diff += usize::from(after[off..off + 3] != [pixel[2], pixel[1], pixel[0]]);
        }
        assert!(
            diff < bgra.len() / 400,
            "scroll frame differs from full render by {diff} pixels"
        );
        for y in (0..v.top).chain(v.bottom..size.bottom) {
            let from = (y * size.right * 3) as usize;
            let to = from + (v.right * 3) as usize;
            assert!(
                before[from..to] == after[from..to],
                "scroll leaked into chrome at y={y}"
            );
        }
        assert_eq!(
            GetNextDlgTabItem(h, Some(ctl(WM_CONFIG_BTN)), false).unwrap(),
            file
        );
        for id in [WM_CONFIG_BTN, FILE_EDIT_ID, DIR_EDIT_ID, FMT_PNG] {
            let child = ctl(id);
            SendMessageW(
                h,
                WM_NEXTDLGCTL,
                Some(WPARAM(child.0 as usize)),
                Some(LPARAM(1)),
            );
            assert_eq!(GetFocus(), child);
            check_rows();
            let bounds = rect(child);
            assert!(
                if matches!(id, FMT_PNG | WM_CONFIG_BTN) {
                    bounds.top >= rect(h).top + v.top && bounds.bottom <= rect(h).top + v.bottom
                } else {
                    bounds.top >= rect(h).top + v.bottom && bounds.bottom <= rect(ctl(IDOK.0)).top
                },
                "Tab did not reveal {id}: {bounds:?}"
            );
            assert_eq!(fixed(), initial);
            if id == DIR_EDIT_ID {
                modal_bitmap_fixture::print(h, "export-scrolled");
            }
        }
        let check = ctl(OVERWRITE_ID);
        let checked = || SendMessageW(check, BM_GETCHECK, None, None).0 == 1;
        assert!(!checked());
        click(OVERWRITE_ID);
        assert!(checked());
        for i in [1, 0] {
            SendMessageW(ctl(SPLIT_COMBO_ID), CB_SETCURSEL, Some(WPARAM(i)), None);
            assert_eq!(IsWindowEnabled(check).as_bool(), i == 0);
            assert!(!checked());
        }
        click(ORIGINAL_DRAFT);
        assert!(!(*draft.get()).beautify.enabled);
        assert!(!IsWindowVisible(ctl(ORIGINAL_DRAFT)).as_bool());
        assert_eq!(fixed(), initial);
        let _ = EnableWindow(h, false);
        SendMessageW(h, WM_COMMAND, Some(WPARAM(IDOK.0 as usize)), None);
        assert!(IsWindow(Some(h)).as_bool() && (*draft.get()).value.is_none());
        let _ = EnableWindow(h, true);
    });
}
