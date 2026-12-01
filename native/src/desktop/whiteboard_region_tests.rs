//! WARP source and monotonic fixture stamps; no WGC, desktop or transport.
use super::*;
use crate::{
    capture_wgc::live::region_frame::SyntheticRegion, live_frames::Frame, live_texture::Texture,
    viewport::Point,
};
use std::sync::{atomic::AtomicBool, Arc};
fn sample(source: &mut SyntheticRegion, time: i64) -> Arc<Frame<Texture>> {
    let texture =
        crate::live_relay_source_runtime::test_texture::texture([96, 128], [7, 20, 90, 255]);
    Arc::new(Frame {
        sequence: time as u64,
        resource: source.sample(texture, time),
    })
}
#[test]
fn explicit_region_rule_masks_the_same_tile_before_and_after_ink_and_rejects_late_changes() {
    let bounds = RECT {
        left: -96,
        top: 0,
        right: 0,
        bottom: 128,
    };
    let mut source = SyntheticRegion::new(bounds);
    let entry = sample(&mut source, 10);
    let mut board = Board::new(bounds);
    board.region = Some(Panel::new(entry.resource.region_capture().unwrap().clone()));
    let panel = board.region.as_ref().unwrap();
    {
        let mut ink = board.ink.borrow_mut();
        ink.select(toolbar::Action::Pen);
        ink.input(WM_LBUTTONDOWN, Point { x: 5., y: 10. }).unwrap();
        ink.input(WM_LBUTTONUP, Point { x: 35., y: 10. }).unwrap();
    }
    let mut inbox = output::Inbox::default();
    let cancel = AtomicBool::new(false);
    let tile = sample(&mut source, 14);
    assert!(
        inbox.receive(&board, tile.clone(), &cancel).is_none(),
        "ordinary pen is not a rule"
    );
    let mark = || {
        panel.begin(&board);
        panel.pointer(&board, WM_LBUTTONDOWN, WPARAM(1), 18, 5);
        panel.pointer(&board, WM_LBUTTONUP, WPARAM(0), 23, 16);
        panel.presented();
        panel.confirm(&board, Some(12));
    };
    panel.confirm(&board, Some(12));
    assert!(panel.rule.borrow().is_none());
    mark();
    assert!(
        inbox.receive(&board, entry.clone(), &cancel).is_none(),
        "before explicit confirmation"
    );
    let alien = sample(&mut SyntheticRegion::new(bounds), 17);
    assert!(
        inbox.receive(&board, alien, &cancel).is_none(),
        "same size, different selection"
    );
    let img = inbox.receive(&board, tile.clone(), &cancel).unwrap();
    let at = |x: usize, y: usize| {
        let i: usize = (y * 96 + x) * 4;
        &img.pixels[i..i + 4]
    };
    assert_eq!(
        at(19, 10),
        [0, 0, 0, 255],
        "pen cannot uncover a concealed pixel"
    );
    assert_ne!(
        at(10, 10),
        [7, 20, 90, 255],
        "visible pen on unmasked section"
    );
    assert_eq!(at(60, 60), [7, 20, 90, 255], "not a black placeholder");
    assert!(inbox.receive(&board, tile, &cancel).is_none(), "replay");
    for kind in ["revoke", "replace", "document"] {
        mark();
        assert!(
            !inbox.interrupt(
                &board,
                sample(
                    &mut source,
                    match kind {
                        "revoke" => 20,
                        "replace" => 21,
                        _ => 22,
                    }
                ),
                || match kind {
                    "revoke" => panel.revoke(),
                    "replace" => mark(),
                    _ => board.ink.borrow_mut().select(toolbar::Action::Clear),
                }
            ),
            "{kind}"
        );
    }
    panel.begin(&board);
    panel.rect.set(Some(RECT {
        left: 100,
        top: 0,
        right: 102,
        bottom: 1,
    }));
    panel.presented();
    panel.confirm(&board, Some(24));
    assert!(panel.rule.borrow().is_none(), "zero-hit geometry");
}
#[test]
fn private_region_board_requires_presented_mark_then_explicit_confirmation() {
    use crate::desktop::workspace_window_fixture::with_private_input_desktop;
    with_private_input_desktop(|| unsafe {
        let _apartment = crate::desktop::Apartment::new().unwrap();
        let bounds = RECT {
            left: 0,
            top: 0,
            right: 700,
            bottom: 150,
        };
        let mut src = SyntheticRegion::new(bounds);
        let texture =
            crate::live_relay_source_runtime::test_texture::texture([700, 150], [0, 0, 0, 255]);
        let tile = src.sample(texture, 1);
        let stamp = tile.region_capture().unwrap().clone();
        let source = crate::live_frames::Source::new();
        let presenter = source.subscribe().unwrap();
        source.publish(tile).unwrap();
        let mut board = Board::new(bounds);
        board.region = Some(Panel::new(stamp));
        let panel = board.region.as_ref().unwrap();
        panel.stream.borrow_mut().source = Some(presenter.observe());
        let h = CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(proc),
            LPARAM(&board as *const _ as isize),
        )
        .unwrap();
        struct Window(HWND);
        impl Drop for Window {
            fn drop(&mut self) {
                unsafe {
                    let _ = DestroyWindow(self.0);
                }
            }
        }
        let _window = Window(h);
        assert!(board.error.take().is_none());
        let mut affinity = 0;
        GetWindowDisplayAffinity(h, &mut affinity).unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = windows::Win32::UI::Input::KeyboardAndMouse::SetFocus(Some(h));
        let send = |m, w, x: isize, y: isize| {
            SendMessageW(h, m, Some(WPARAM(w)), Some(LPARAM(x | (y << 16))))
        };
        send(WM_LBUTTONDOWN, 1, 5, 90); // first action of the region-only toolbar
        send(WM_LBUTTONDOWN, 1, 10, 10);
        send(WM_LBUTTONUP, 0, 35, 40);
        assert!(panel.rule.borrow().is_none());
        send(WM_TIMER, TIMER, 0, 0); // submit the real protected preview
        send(WM_KEYDOWN, 13, 0, 0);
        assert_eq!(
            panel.rule.borrow().as_ref().unwrap().rect,
            RECT {
                left: 10,
                top: 10,
                right: 36,
                bottom: 41
            }
        );
        let after = panel.rule.borrow().as_ref().unwrap().after;
        // Drive the dialog's real second timer and D2D presentation on the
        // private window; it must not replace the ordinary Live cursor or
        // use the transparent overlay as a source.
        for value in [31u8, 63] {
            let tile = crate::live_relay_source_runtime::test_texture::texture(
                [700, 150],
                [value, 12, 0, 255],
            );
            source
                .publish(src.sample(tile, after + i64::from(value)))
                .unwrap();
            let deadline = Instant::now() + std::time::Duration::from_secs(8);
            loop {
                send(WM_TIMER, stream::TICK, 0, 0);
                assert!(board.error.take().is_none() && !board.closed.get());
                if panel.stream.borrow().preview().is_some_and(|im| {
                    let at = |x: usize| {
                        &im.pixels
                            [(3 * im.width as usize + x) * 4..(3 * im.width as usize + x) * 4 + 4]
                    };
                    at(4) == [0, 0, 0, 255] && at(80) == [value, 12, 0, 255]
                }) {
                    break;
                }
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        }
        send(WM_LBUTTONDOWN, 1, 650, 90);
        assert!(panel.rule.borrow().is_none());
        assert!(panel.stream.borrow().preview().is_none());
        source.close();
        send(WM_TIMER, stream::TICK, 0, 0);
        assert!(board.closed.get());
    });
}
#[test]
fn non_whiteboard_effect_tool_is_rejected_by_region_output() {
    let bounds = RECT {
        left: 0,
        top: 0,
        right: 96,
        bottom: 128,
    };
    let mut source = SyntheticRegion::new(bounds);
    let entry = sample(&mut source, 10);
    let mut board = Board::new(bounds);
    board.region = Some(Panel::new(entry.resource.region_capture().unwrap().clone()));
    {
        let mut ink = board.ink.borrow_mut();
        ink.editor
            .begin(crate::editor::Tool::Mosaic, Point { x: 4., y: 4. })
            .unwrap();
        ink.editor.mark_effect_rect().unwrap();
        ink.editor.extend(Point { x: 24., y: 24. }).unwrap();
        assert!(ink.editor.commit());
    }
    let panel = board.region.as_ref().unwrap();
    panel.begin(&board);
    panel.pointer(&board, WM_LBUTTONDOWN, WPARAM(1), 18, 5);
    panel.pointer(&board, WM_LBUTTONUP, WPARAM(0), 23, 16);
    panel.presented();
    panel.confirm(&board, Some(12));
    let rule = panel.rule.borrow().clone().unwrap();
    assert!(!output::current(&board, &rule));
    let mut inbox = output::Inbox::default();
    assert!(inbox
        .receive(&board, sample(&mut source, 14), &AtomicBool::new(false))
        .is_none());
}
