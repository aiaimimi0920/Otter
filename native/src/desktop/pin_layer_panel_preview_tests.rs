//! Compare clipped owner draws against fresh, uncached GDI replays. All DCs
//! are private top-down DIBs; no screen capture, cursor or HWND is required.
use super::*;

const SIZE: (u32, u32) = (256, 128);
const VIEW: RECT = RECT {
    left: 13,
    top: 9,
    right: 269,
    bottom: 137,
};

fn fixture(run: impl FnOnce(&mut Dialog)) {
    let data = [12, 42, 18, 255].repeat((SIZE.0 * SIZE.1) as usize);
    let lease = pixels::reserve(data.capacity()).unwrap();
    let src = Pixels::from_reserved(data, lease);
    let stack = LayerStack::from_base(SIZE, src.clone(), "Base".into()).unwrap();
    let mut panel = Panel {
        size: SIZE,
        tool: MASK,
        radius: 2,
        ..Panel::default()
    };
    run(&mut Dialog {
        panel: &mut panel,
        stack: &stack,
        active: &stack.layers[0],
        preview: paint::Thumbnail::new(SIZE, &src).unwrap(),
        ink: RefCell::default(),
        first: 0,
        drag: None,
        action: None,
        can_undo: false,
        can_redo: false,
    });
}

fn bitmap() -> Bitmap {
    Bitmap::new(D2D_SIZE_U {
        width: 300,
        height: 160,
    })
    .unwrap()
}

fn draw(dialog: &Dialog, target: &Bitmap, damage: Option<RECT>) {
    unsafe {
        let dc = target.dc();
        let saved = SaveDC(dc);
        assert_ne!(saved, 0);
        if let Some(r) = damage {
            assert_ne!(
                IntersectClipRect(dc, r.left, r.top, r.right, r.bottom),
                RGN_ERROR
            );
        }
        dialog.draw(&DRAWITEMSTRUCT {
            CtlID: PREVIEW.into(),
            hDC: dc,
            rcItem: VIEW,
            ..Default::default()
        });
        RestoreDC(dc, saved).ok().unwrap();
    }
}

fn compare(dialog: &Dialog, target: &Bitmap, reference: &Bitmap, rect: RECT, accent: u32) {
    unsafe {
        Cache::default().paint(dialog, reference.dc(), rect, rect, accent, false);
    }
    let read = |b: &Bitmap| {
        let width = (rect.right - rect.left) as u32;
        let mut bytes = vec![0; (width * (rect.bottom - rect.top) as u32 * 4) as usize];
        b.copy_rect(rect.left as u32, rect.top as u32, width, &mut bytes)
            .unwrap();
        bytes
    };
    let actual = read(target);
    let expected = read(reference);
    let mismatch = actual.iter().zip(&expected).position(|(a, b)| a != b);
    assert_eq!(
        mismatch, None,
        "tool {}: first differing byte",
        dialog.panel.tool
    );
}

fn append(d: &mut Dialog, next: Coord) -> Option<RECT> {
    let Some(Drag::Canvas(path)) = &mut d.drag else {
        panic!("missing drag")
    };
    let dirty = guides::damage(d.panel, VIEW, path, next);
    path.push(next);
    dirty
}

#[test]
fn long_drag_maps_only_new_points_and_reuses_committed_mask_and_pens() {
    fixture(|d| {
        let target = bitmap();
        let reference = bitmap();
        for i in 0..32 {
            let x = i * 8;
            assert!(d.select_path(vec![(x, 20), (x + 2, 32), (x + 4, 25), (x + 6, 55)]));
        }
        d.panel.tool = BRUSH;
        d.replace_drag(Some(Drag::Canvas(vec![(0, 40)])));
        draw(d, &target, None);
        let mut copied = 256 * 128;
        for x in 1..256 {
            let dirty = append(d, (x, 40 + x % 9)).unwrap();
            let clip = intersection(dirty, VIEW).unwrap();
            copied += (clip.right - clip.left) * (clip.bottom - clip.top);
            draw(d, &target, Some(dirty));
        }
        compare(d, &target, &reference, VIEW, modal_shell::accent());
        {
            let cache = d.ink.borrow();
            assert_eq!(cache.base.as_ref().unwrap().drawn, 32);
            // Full replay: 256 * 128 + sum(1..=256) = 65,664 point mappings,
            // and 256 * 33 = 8,448 pen creations for this same input.
            assert_eq!((cache.selection.mapped, cache.drag.mapped), (128, 256));
            assert_eq!((cache.selection.pens, cache.drag.pens), (1, 1));
            assert!(copied < 256 * 128 * 256 / 32);
        }
        d.replace_drag(None);
        d.panel.tool = MASK;
        assert!(d.select_path(vec![(45, 70), (59, 71)]));
        assert!(!d.select_path(vec![(80, 80); mask::MAX_POINTS]));
        draw(d, &target, None);
        assert_eq!(d.ink.borrow().selection.mapped, 130);
        compare(d, &target, &reference, VIEW, modal_shell::accent());
    });
}

#[test]
fn clipped_guides_match_full_replay_after_closure_cancel_replacement_and_resize() {
    fixture(|d| {
        let target = bitmap();
        let reference = bitmap();
        let accent = modal_shell::accent();
        assert!(d.select_path(vec![(12, 7), (250, 72)]));
        for tool in [BRUSH, ERASE, MASK, LASSO, MOVE, BOX] {
            d.panel.tool = tool;
            d.panel.radius = 11;
            d.replace_drag(Some(Drag::Canvas(vec![(126, 40)])));
            draw(d, &target, None);
            for p in [(110, 50), (100, 91), (89, 46), (0, 0), (255, 127)] {
                let dirty = append(d, p);
                assert_eq!(dirty.is_none(), matches!(tool, MOVE | BOX));
                draw(d, &target, dirty);
                compare(d, &target, &reference, VIEW, accent);
            }
            d.replace_drag(None);
            draw(d, &target, None);
            compare(d, &target, &reference, VIEW, accent);
        }
        d.panel.tool = LASSO;
        assert!(d.select_path(vec![(23, 3), (83, 110), (221, 78)]));
        draw(d, &target, None);
        compare(d, &target, &reference, VIEW, accent);
        d.replace_drag(Some(Drag::Canvas(vec![(31, 39), (10, 4), (88, 85)])));
        let smaller = RECT {
            right: 168,
            bottom: 87,
            ..VIEW
        };
        for (r, color) in [(VIEW, accent), (VIEW, 0x78a9c5), (smaller, 0x78a9c5)] {
            unsafe {
                d.ink.borrow_mut().paint(d, target.dc(), r, r, color, true);
            }
            compare(d, &target, &reference, r, color);
        }
    });
}
