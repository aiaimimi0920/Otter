//! Dispatch to an actual top-level HWND on a non-input desktop. The only
//! texture is locally created WARP data; neither WGC nor enumeration is run.
use super::*;
use std::sync::Arc;
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
        UI::WindowsAndMessaging::*,
    },
};
struct Desktop(HDESK, HDESK);
impl Desktop {
    unsafe fn enter() -> Self {
        let t = GetCurrentThreadId();
        let old = GetThreadDesktop(t).unwrap();
        let name = HSTRING::from(format!("Otter.F13.Monitor.{}.{t}", std::process::id()));
        let d = CreateDesktopW(
            &name,
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            DESKTOP_CREATEWINDOW.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0,
            None,
        )
        .unwrap();
        let guard = Self(old, d);
        SetThreadDesktop(d).unwrap();
        guard
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        unsafe {
            SetThreadDesktop(self.0).unwrap();
            CloseDesktop(self.1).unwrap()
        }
    }
}
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.0).unwrap() }
    }
}
fn window() -> Window {
    Window(unsafe {
        CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            None,
            WS_POPUP,
            0,
            0,
            3,
            2,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    })
}
fn output() -> Output {
    Output {
        id: format!("monitor-{}", "a".repeat(64)),
        bounds: RECT {
            left: -3,
            top: 0,
            right: 0,
            bottom: 2,
        },
        dpi: [144, 144],
    }
}
unsafe fn notify(h: HWND, msg: u32) {
    let bounds = output().bounds;
    SendMessageW(
        h,
        msg,
        Some(WPARAM(if msg == WM_DEVICECHANGE { 7 } else { 0 })),
        Some(LPARAM(if msg == WM_DPICHANGED {
            &raw const bounds as isize
        } else {
            0
        })),
    );
}
#[test]
fn private_window_invalidates_before_selection_during_item_creation_and_on_exit() {
    std::thread::spawn(|| unsafe {
        let _d = Desktop::enter();
        for msg in [WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DEVICECHANGE] {
            let h = window();
            let (_owner, p) = Picker::begin(h.0).unwrap();
            notify(h.0, msg);
            assert!(p.0.choose(Some(output())).is_none());
            let (_new, p) = Picker::begin(h.0).unwrap();
            let c =
                p.0.choose(Some(output()))
                    .unwrap()
                    .confirm_at(Some(&output()), 5)
                    .unwrap();
            assert!(Binding::establish(
                &c,
                || Some(output()),
                || {
                    notify(h.0, msg);
                    Ok(())
                }
            )
            .is_err());
        }
        let h = window();
        let (owner, p) = Picker::begin(h.0).unwrap();
        drop(h);
        assert!(p.0.choose(Some(output())).is_none());
        drop(owner);
    })
    .join()
    .unwrap();
}
#[test]
fn private_window_and_warp_copy_reject_old_or_interrupted_frames_without_publishing() {
    std::thread::spawn(|| unsafe {
        let _d = Desktop::enter();
        let h = window();
        let (context, texture, _, expected) = live_texture::readback::tests::fixture();
        let cancel = AtomicBool::new(false);
        for reason in ["stale", "during copy", "wrong route", "observer exit"] {
            let (owner, p) = Picker::begin(h.0).unwrap();
            let mut gate =
                p.0.choose(Some(output()))
                    .unwrap()
                    .confirm_at(Some(&output()), 5)
                    .unwrap();
            let first = copy(
                &mut gate,
                Some(6),
                [3, 2],
                &context,
                &texture,
                &cancel,
                || Some(output()),
            )
            .unwrap();
            assert!(gate.local_pixels(&first).is_some());
            // Read only the independent synthetic GPU copy for the positive control.
            let frame = Arc::new(crate::live_frames::Frame {
                sequence: 1,
                resource: first.pixels,
            });
            let bytes = live_texture::readback::read(frame, &cancel).unwrap();
            assert_eq!(bytes.pixels.as_ref(), expected.as_slice());
            let retained = copy(
                &mut gate,
                Some(7),
                [3, 2],
                &context,
                &texture,
                &cancel,
                || Some(output()),
            )
            .unwrap();
            if reason == "observer exit" {
                drop(owner)
            }
            let mut calls = 0;
            let outcome = copy(
                &mut gate,
                Some(if reason == "stale" { 7 } else { 8 }),
                [3, 2],
                &context,
                &texture,
                &cancel,
                || {
                    calls += 1;
                    let mut out = output();
                    if calls == 2 {
                        if reason == "during copy" {
                            notify(h.0, WM_DEVICECHANGE)
                        }
                        if reason == "wrong route" {
                            out.id = format!("monitor-{}", "b".repeat(64))
                        }
                    }
                    Some(out)
                },
            );
            assert!(outcome.is_err(), "{reason}");
            assert!(gate.local_pixels(&retained).is_none());
            assert_eq!(
                calls,
                if matches!(reason, "during copy" | "wrong route") {
                    2
                } else {
                    0
                },
                "{reason}"
            );
        }
    })
    .join()
    .unwrap();
}
