use super::*;

#[test]
fn recording_tolerance_intersects_without_expanding_or_retargeting() {
    let bounds = (-200, 10, 100, 150);
    let inside = Region {
        left: -200,
        top: 10,
        width: 300,
        height: 140,
    };
    for offset in [0, 1, 2, 16, 17] {
        let requested = Region {
            left: -200 - offset,
            top: 10 - offset,
            width: 300 + 2 * offset,
            height: 140 + 2 * offset,
        };
        assert_eq!(
            bounded_region(requested, bounds, 16).ok(),
            (offset <= 16).then_some(inside),
            "offset {offset}"
        );
        assert_eq!(
            bounded_region(requested, bounds, 0).ok(),
            (offset == 0).then_some(inside)
        );
    }
    let partial = Region {
        left: -202,
        top: 30,
        width: 102,
        height: 60,
    };
    assert_eq!(
        bounded_region(partial, bounds, 16).unwrap(),
        Region {
            left: -200,
            width: 100,
            ..partial
        }
    );
    for invalid in [
        Region {
            width: 2,
            ..partial
        },
        Region {
            left: i32::MAX,
            ..partial
        },
    ] {
        assert_eq!(
            bounded_region(invalid, bounds, 16).unwrap_err(),
            OUTSIDE_TARGET
        );
    }
}

impl Target {
    // Geometry only, for the hidden dialog's synthetic CaptureSource. These
    // invalid handles cannot authorize screen reads or wheel delivery.
    pub(in crate::desktop) fn synthetic_bounds(selection: Region) -> Self {
        let bounds = (0, 0, 256, 256);
        Self {
            identity: Identity {
                window: 0,
                root: 0,
                process: 0,
                thread: 0,
                bounds,
                child_bounds: bounds,
                dpi: 96,
            },
            selection,
            point: center(selection).unwrap(),
            region: selection,
        }
    }
}

const TEST_REGION: Region = Region {
    left: 0,
    top: 0,
    width: 100,
    height: 100,
};
#[test]
fn relocating_preserves_identity_or_downgrades_outside_the_window() {
    let identity = Identity {
        window: 1,
        root: 2,
        process: 3,
        thread: 4,
        bounds: (-100, -100, 100, 100),
        child_bounds: (-100, -100, 100, 100),
        dpi: 96,
    };
    let target = Target {
        identity,
        selection: TEST_REGION,
        point: (0, 0),
        region: TEST_REGION,
    };
    let region = Region {
        left: -90,
        top: -80,
        width: 20,
        height: 10,
    };
    let next = target.region_target(region).unwrap().unwrap();
    assert_eq!(next.identity, identity);
    assert_eq!(next.point, (-80, -75));
    assert_eq!(next.region, region);
    assert_eq!(target.point, (0, 0));
    let back = next
        .region_target(Region {
            left: -8,
            ..TEST_REGION
        })
        .unwrap()
        .unwrap();
    assert_eq!(
        back.point,
        (50, 50),
        "restore the scrollable hit instead of moving to the sidebar"
    );
    let split = Target {
        identity: Identity {
            child_bounds: (-95, -90, 60, 60),
            ..identity
        },
        ..target.clone()
    };
    let inside = split.region_target(region).unwrap().unwrap();
    assert_eq!(
        inside.bounds(),
        identity.bounds,
        "binding cannot shrink while panning"
    );
    let child = Target {
        selection: region,
        ..inside
    };
    assert_eq!(child.bounds(), child.identity.child_bounds);
    assert!(child
        .region_target(Region { left: 41, ..region })
        .unwrap()
        .is_none());
    assert!(target
        .region_target(Region { left: 90, ..region })
        .unwrap()
        .is_none());
    assert!(target
        .region_target(Region {
            left: -101,
            ..region
        })
        .unwrap()
        .is_none());
    assert!(target
        .region_target(Region {
            left: i32::MAX,
            ..region
        })
        .is_err());
    let wide = Target {
        identity: Identity {
            bounds: (0, 0, 50000, 50000),
            ..identity
        },
        point: (0, 0),
        selection: TEST_REGION,
        region: TEST_REGION,
    };
    assert!(wide
        .region_target(Region {
            left: 40000,
            top: 0,
            width: 20,
            height: 20
        })
        .unwrap()
        .is_none());
}
#[test]
fn signed_coordinates_and_both_wheel_directions_are_preserved() {
    let point = center(Region {
        left: -2000,
        top: -100,
        width: 200,
        height: 100,
    })
    .unwrap();
    assert_eq!(point, (-1900, -50));
    for (axis, expected_msg, expected) in [
        (Axis::Vertical, WM_MOUSEWHEEL, -120),
        (Axis::Horizontal, WM_MOUSEHWHEEL, 120),
    ] {
        for forward in [true, false] {
            let (msg, wp, lp) = message(axis, forward, point);
            assert_eq!(msg, expected_msg);
            assert_eq!(
                ((wp.0 >> 16) as u16) as i16,
                if forward { expected } else { -expected }
            );
            assert_eq!(wp.0 & 0xffff, 0);
            assert_eq!((lp.0 as u16) as i16, -1900);
            assert_eq!(((lp.0 >> 16) as u16) as i16, -50);
        }
    }
    for region in [
        Region {
            left: 40000,
            top: 0,
            width: 10,
            height: 10,
        },
        Region {
            left: i32::MAX,
            top: 0,
            width: 2,
            height: 2,
        },
        Region {
            left: 0,
            top: 0,
            width: 0,
            height: 2,
        },
    ] {
        assert!(center(region).is_err());
    }
}
#[test]
fn changed_identity_same_thread_and_cancellation_never_send() {
    let initial = Identity {
        window: 1,
        root: 2,
        process: 3,
        thread: 4,
        bounds: (0, 0, 100, 100),
        child_bounds: (0, 0, 100, 100),
        dpi: 96,
    };
    let target = Target {
        identity: initial,
        selection: TEST_REGION,
        point: (50, 50),
        region: TEST_REGION,
    };
    let count = std::cell::Cell::new(0);
    assert!(
        send_checked(&target, initial, 5, &AtomicBool::new(false), || {
            count.set(count.get() + 1);
            Ok(())
        })
        .is_ok()
    );
    assert_eq!(count.get(), 1);
    for changed in [
        Identity {
            window: 9,
            ..initial
        },
        Identity { root: 9, ..initial },
        Identity {
            dpi: 144,
            ..initial
        },
        Identity {
            process: 9,
            ..initial
        },
        Identity {
            thread: 9,
            ..initial
        },
        Identity {
            bounds: (1, 0, 101, 100),
            ..initial
        },
        Identity {
            child_bounds: (1, 1, 99, 99),
            ..initial
        },
    ] {
        assert!(
            send_checked(&target, changed, 5, &AtomicBool::new(false), || panic!(
                "unexpected delivery"
            ))
            .is_err()
        );
    }
    assert!(
        send_checked(&target, initial, 4, &AtomicBool::new(false), || panic!(
            "same-thread delivery"
        ))
        .is_err()
    );
    assert!(
        send_checked(&target, initial, 5, &AtomicBool::new(true), || panic!(
            "cancelled delivery"
        ))
        .is_err()
    );
    let cancel = AtomicBool::new(false);
    assert!(send_checked(&target, initial, 5, &cancel, || {
        cancel.store(true, Ordering::Release);
        Ok(())
    })
    .is_err());
    assert!(
        send_checked(&target, initial, 5, &AtomicBool::new(false), || Err(
            "injected timeout".into()
        ))
        .is_err()
    );
}

#[test]
fn sample_witnesses_use_bounded_interior_and_signed_physical_coordinates() {
    assert_eq!(probe_axis(-100, 1), [-100; 3]);
    assert_eq!(probe_axis(-100, 2), [-100, -99, -99]);
    assert_eq!(probe_axis(-100, 64), [-96, -68, -41]);
    assert_eq!(probe_axis(-100, 1024), [-92, 412, 915]);
    assert_eq!(probe_axis(i32::MAX - 20, 20)[2], i32::MAX - 2);
}

#[test]
fn vertical_wheel_after_left_pan_has_a_distinct_receiver_message_time() {
    // A quiet receiver can get multiple synchronous wheels without ever
    // dequeuing a message. Model the timestamp check used by Chromium on Windows.
    unsafe extern "system" fn receiver(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => LRESULT(GetMessageTime() as isize),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
    unsafe {
        let class = windows::core::w!("Otter.Test.WheelClock");
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap();
        assert_ne!(
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(receiver),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            }),
            0
        );
        let window = crate::desktop::Window(
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                class,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap(),
        );
        let hwnd = window.0;
        let wheel = |axis, forward| {
            let raw = hwnd.0 as usize;
            let worker = std::thread::spawn(move || {
                let (msg, wp, lp) = message(axis, forward, (41, 53));
                let mut stamp = 0;
                assert_ne!(
                    SendMessageTimeoutW(
                        HWND(raw as *mut _),
                        msg,
                        wp,
                        lp,
                        SMTO_ABORTIFHUNG | SMTO_BLOCK | SMTO_ERRORONEXIT,
                        1000,
                        Some(&mut stamp)
                    )
                    .0,
                    0
                );
                stamp as u32
            });
            let mut msg = MSG::default();
            while !worker.is_finished() {
                // Service synchronous messages only; no timer, paint or real mouse input.
                let _ = PeekMessageW(&mut msg, Some(hwnd), WM_APP, WM_APP, PM_NOREMOVE);
                std::thread::yield_now();
            }
            worker.join().unwrap()
        };
        let drain = || {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, Some(hwnd), 0, 0, PM_REMOVE).as_bool() {
                assert_eq!(msg.message, WM_NULL, "never enqueue another wheel");
                DispatchMessageW(&msg);
            }
        };
        PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)).unwrap();
        drain();
        let cancel = AtomicBool::new(false);
        wheel(Axis::Vertical, true);
        settle_navigation(Axis::Vertical, &cancel, || panic!("vertical fast path")).unwrap();
        let left = wheel(Axis::Horizontal, false);
        settle_navigation(Axis::Horizontal, &cancel, || Ok(hwnd)).unwrap();
        drain();
        let up = wheel(Axis::Vertical, false);
        assert_eq!(
            settle_navigation(Axis::Horizontal, &cancel, || Err("target changed".into())),
            Err("target changed".into())
        );
        cancel.store(true, Ordering::Release);
        assert!(settle_navigation(Axis::Horizontal, &cancel, || panic!("cancelled")).is_err());
        drop(window);
        UnregisterClassW(class, Some(instance.into())).unwrap();
        assert_ne!(
            left, up,
            "the receiver would discard the upward wheel as diagonal input"
        );
    }
}
