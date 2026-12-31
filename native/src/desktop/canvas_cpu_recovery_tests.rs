//! Real D3D11-to-CPU fallback and production transparent-pin submission; induce failure with an unmatched Pop at EndDraw, not fabricated driver removal.
use super::*;
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use windows::core::Error;
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, E_FAIL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, DispatchMessageW, GetWindowLongPtrW, IsWindow, PeekMessageW, SendMessageW,
    SetWindowLongPtrW, GWLP_USERDATA, GWLP_WNDPROC, GWL_EXSTYLE, MSG, PM_REMOVE, WM_PAINT,
    WM_STYLECHANGING, WM_TIMER, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP,
};

unsafe fn settle(state: &crate::desktop::State, hwnd: HWND) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while state.canvas.borrow().render_suspended() {
        assert!(Instant::now() < deadline, "retirement did not complete");
        let mut message = MSG::default();
        while PeekMessageW(&mut message, Some(hwnd), WM_TIMER, WM_TIMER, PM_REMOVE).as_bool() {
            DispatchMessageW(&message);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn pin_d3d11_failure_retires_then_presents_cpu_with_opacity_and_sticky_selection() {
    for (direct_compatibility, d3d12) in [(false, false), (true, false), (false, true)] {
        software_tests::fixture_mode(true, |state, hwnd| unsafe {
            {
                let mut canvas = state.canvas.borrow_mut();
                canvas.software_renderer = false;
                canvas.compatibility_renderer = direct_compatibility;
                if d3d12 {
                    canvas.primary = crate::desktop::render_surface::Primary::D3d12;
                }
                canvas.window_opacity = 0.5;
            }
            SendMessageW(hwnd, WM_PAINT, None, None);
            if !direct_compatibility {
                let mut canvas = state.canvas.borrow_mut();
                let surface = &canvas.target.as_ref().unwrap().surface;
                if d3d12 {
                    assert!(matches!(surface, RenderSurface::D3d12(_)));
                } else {
                    assert!(matches!(surface, RenderSurface::D3d11(_)));
                    assert!(!surface.is_d3d11_warp());
                }
                assert!(canvas
                    .target
                    .as_mut()
                    .unwrap()
                    .surface
                    .draw(|target| {
                        target.PopAxisAlignedClip();
                        Ok(())
                    })
                    .is_err());
                drop(canvas);
                SendMessageW(hwnd, WM_PAINT, None, None);
                settle(state, hwnd);
                SendMessageW(hwnd, WM_PAINT, None, None);
            }
            if d3d12 {
                let mut canvas = state.canvas.borrow_mut();
                let surface = &mut canvas.target.as_mut().unwrap().surface;
                assert!(matches!(surface, RenderSurface::D3d11(_)) && !surface.is_d3d11_warp());
                assert!(surface
                    .draw(|t| {
                        t.PopAxisAlignedClip();
                        Ok(())
                    })
                    .is_err());
                drop(canvas);
                SendMessageW(hwnd, WM_PAINT, None, None);
                settle(state, hwnd);
                SendMessageW(hwnd, WM_PAINT, None, None);
            }
            let mut canvas = state.canvas.borrow_mut();
            assert!(matches!(
                canvas.target.as_ref().unwrap().surface,
                RenderSurface::D3d11(_)
            ));
            assert!(canvas.target.as_ref().unwrap().surface.is_d3d11_warp());
            let stamp = canvas.editor.document_stamp();
            let count = canvas.confirmed_paints;
            assert!(canvas
                .target
                .as_mut()
                .unwrap()
                .surface
                .draw(|_| Err(Error::new(E_FAIL, "business")))
                .is_err());
            assert!(!canvas.recover_render());
            assert!(canvas
                .target
                .as_mut()
                .unwrap()
                .surface
                .draw(|target| {
                    target.PopAxisAlignedClip();
                    Ok(())
                })
                .is_err());
            drop(canvas);
            SendMessageW(hwnd, WM_PAINT, None, None);
            assert!(state.canvas.borrow().render_suspended());
            assert_eq!(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
                0
            );
            settle(state, hwnd);
            assert!(state.canvas.borrow().software_renderer);
            SendMessageW(hwnd, WM_PAINT, None, None);
            assert!(state.error.borrow().is_none());
            assert_eq!(state.canvas.borrow().confirmed_paints, count + 1);
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_EX_LAYERED.0, 0);
            assert_ne!(style & WS_EX_NOREDIRECTIONBITMAP.0, 0);
            assert!(stamp.matches(&state.canvas.borrow().editor));
            state.canvas.borrow_mut().discard_device();
            SendMessageW(hwnd, WM_PAINT, None, None);
            assert!(state
                .canvas
                .borrow()
                .target
                .as_ref()
                .unwrap()
                .surface
                .is_software());
            assert_eq!(state.canvas.borrow().confirmed_paints, count + 2);
        });
    }
}

#[test]
fn warp_failure_preserves_submitted_redaction_selection_and_history() {
    use crate::{desktop::ruler_surface::Strip, editor::Tool, viewport::Point};
    software_tests::fixture_mode(true, |state, hwnd| unsafe {
        let mut c = crate::desktop::edit_properties::redaction_output_tests::fixture(true);
        c.select_tool(Tool::Rectangle);
        assert!(c.pointer_down(Point { x: 36., y: 6. }));
        c.pointer_move(Point { x: 52., y: 30. });
        assert!(c.pointer_up(Point { x: 52., y: 30. }));
        c.select_tool(Tool::Select);
        c.selected = Some((1, c.editor.revision()));
        c.viewport.origin = Point::default();
        c.viewport.scale = 96. / windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) as f32;
        c.compatibility_renderer = true;
        c.software_renderer = false;
        c.window_opacity = 0.75;
        let stamp = c.editor.document_stamp();
        *state.canvas.borrow_mut() = c;
        let samples = || {
            let c = state.canvas.borrow();
            assert_eq!(c.selected_index(), Some(1));
            assert_eq!(c.window_opacity, 0.75);
            assert!(stamp.matches(&c.editor));
            [20, 55].map(|x| {
                c.ruler_strip(Strip {
                    x,
                    y: if x == 20 { 20 } else { 55 },
                    w: 1,
                    h: 1,
                })
                .unwrap()
                .pixels
                .to_vec()
            })
        };
        SendMessageW(hwnd, WM_PAINT, None, None);
        let before = samples();
        assert_eq!(before, [vec![64, 64, 64, 255], vec![31, 77, 95, 255]]);
        {
            let mut c = state.canvas.borrow_mut();
            let surface = &mut c.target.as_mut().unwrap().surface;
            assert!(surface.is_d3d11_warp());
            assert!(surface
                .draw(|target| {
                    target.PopAxisAlignedClip();
                    Ok(())
                })
                .is_err());
        }
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert!(state.canvas.borrow().render_suspended());
        settle(state, hwnd);
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert!(state.error.borrow().is_none());
        assert!(state.canvas.borrow().software_renderer);
        assert_eq!(samples(), before);
        let mut c = state.canvas.borrow_mut();
        assert!(c.editor.undo());
        assert_eq!(c.editor.elements().len(), 1);
        assert!(c.editor.elements()[0].solid_mask.is_some());
        assert!(c.editor.redo());
        assert_eq!(c.editor.elements().len(), 2);
        assert!(!c.editor.redo());
    });
}

#[test]
fn workspace_d3d11_failure_requires_real_retirement_before_cpu() {
    software_tests::fixture(|state, hwnd| unsafe {
        state.canvas.borrow_mut().software_renderer = false;
        state.canvas.borrow_mut().compatibility_renderer = true;
        SendMessageW(hwnd, WM_PAINT, None, None);
        let mut canvas = state.canvas.borrow_mut();
        assert!(matches!(
            canvas.target.as_ref().unwrap().surface,
            RenderSurface::D3d11(_)
        ));
        let stamp = canvas.editor.document_stamp();
        let count = canvas.confirmed_paints;
        // Error codes cannot authorize bypassing DComp. Only actual EndDraw failure enters bounded retirement; this does not simulate driver removal.
        assert!(!canvas.recover_render_after(D2DERR_RECREATE_TARGET));
        assert!(canvas
            .target
            .as_mut()
            .unwrap()
            .surface
            .draw(|target| {
                target.PopAxisAlignedClip();
                Ok(())
            })
            .is_err());
        drop(canvas);
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert!(state.canvas.borrow().render_suspended());
        assert!(!state.canvas.borrow().can_request_render());
        settle(state, hwnd);
        assert!(state.canvas.borrow().software_renderer);
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert!(state.error.borrow().is_none());
        assert!(state
            .canvas
            .borrow()
            .target
            .as_ref()
            .unwrap()
            .surface
            .is_software());
        assert!(stamp.matches(&state.canvas.borrow().editor));
        assert_eq!(state.canvas.borrow().confirmed_paints, count + 1);
    });
}

#[test]
fn initial_software_pin_presents_without_a_gpu_or_style_preparation_by_caller() {
    software_tests::fixture_mode(true, |state, hwnd| unsafe {
        state.canvas.borrow_mut().window_opacity = 0.25;
        let stamp = state.canvas.borrow().editor.document_stamp();
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert!(state.error.borrow().is_none());
        assert!(state
            .canvas
            .borrow()
            .target
            .as_ref()
            .unwrap()
            .surface
            .is_software());
        assert_eq!(state.canvas.borrow().confirmed_paints, 1);
        assert!(stamp.matches(&state.canvas.borrow().editor));
        assert_ne!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
            0
        );
    });
}

thread_local! {
    static REENTER: Cell<u8> = const { Cell::new(0) };
    static BORROW_FAILED: Cell<bool> = const { Cell::new(false) };
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_STYLECHANGING {
        let mode = REENTER.replace(0);
        let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const crate::desktop::State;
        if !pointer.is_null() && mode != 0 {
            if mode == 2 {
                let _ = DestroyWindow(hwnd);
            } else {
                match (*pointer).canvas.try_borrow_mut() {
                    Ok(mut canvas) => {
                        if canvas
                            .replace_image(Image {
                                width: 2,
                                height: 2,
                                pixels: vec![255; 16].into(),
                            })
                            .is_err()
                        {
                            BORROW_FAILED.set(true);
                        }
                    }
                    Err(_) => BORROW_FAILED.set(true),
                }
                SendMessageW(hwnd, WM_PAINT, None, None);
            }
        }
    }
    crate::desktop::procedure::window_proc(hwnd, msg, wp, lp)
}

#[test]
fn style_reentry_rejects_old_document_frame_and_allows_next_software_paint() {
    software_tests::fixture_mode(true, |state, hwnd| unsafe {
        BORROW_FAILED.set(false);
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, procedure as *const () as isize);
        REENTER.set(1);
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert_eq!(REENTER.get(), 0);
        assert!(!BORROW_FAILED.get());
        assert_eq!(state.canvas.borrow().confirmed_paints, 0);
        assert_eq!(
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0,
            0
        );
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert!(state.error.borrow().is_none());
        assert_eq!(state.canvas.borrow().confirmed_paints, 1);
    });
}

#[test]
fn style_reentry_destroy_revokes_transaction_and_never_confirms_a_frame() {
    software_tests::fixture_mode(true, |state, hwnd| unsafe {
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, procedure as *const () as isize);
        REENTER.set(2);
        SendMessageW(hwnd, WM_PAINT, None, None);
        assert_eq!(REENTER.get(), 0);
        assert!(!state.lifetime.owns(hwnd));
        assert!(!IsWindow(Some(hwnd)).as_bool());
        assert_eq!(state.canvas.borrow().confirmed_paints, 0);
    });
}
