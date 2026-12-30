//! Reproducible 4K source, synthetic invalidations on a private desktop. Windows can cap the HWND size.
//! Measure synchronous work, not screen scanout. Run each pin count in a fresh process.
use super::*;
use desktop::{
    canvas::Canvas,
    pin_window::{animation, preview, stationary},
};
use windows::Win32::{System::SystemServices::MK_CONTROL, UI::HiDpi::GetDpiForWindow};

unsafe fn setup(app: &mut Application, pins: usize) {
    for index in 0..pins {
        if index != 0 {
            app.add_window(false).unwrap();
        }
        let doc = &app.documents[index];
        let host = doc.window.0;
        let mut c =
            desktop::edit_properties::redaction_output_tests::fixture_sized(true, 3840, 2160);
        c.software_renderer = true;
        c.select_tool(Tool::Pan);
        c.viewport.origin = ImagePoint::default();
        c.viewport.scale = 96. / GetDpiForWindow(host) as f32;
        *doc.state.canvas.borrow_mut() = c;
        SetWindowPos(
            host,
            None,
            100 + index as i32 * 20,
            100,
            3840,
            2160,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW,
        )
        .unwrap();
    }
    app.sync_workspace_chrome(true);
    for doc in &app.documents {
        let host = doc.window.0;
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        assert!(stationary::active(&doc.state) && preview::fresh(&doc.state));
        SendMessageW(host, WM_PAINT, None, None);
    }
}

unsafe fn wheel(host: HWND, delta: i16) {
    let mut keys = [0; 256];
    keys[VK_CONTROL.0 as usize] = 0x80;
    SetKeyboardState(&keys).unwrap();
    SendMessageW(
        host,
        WM_MOUSEWHEEL,
        Some(WPARAM(
            ((delta as u16 as usize) << 16) | MK_CONTROL.0 as usize,
        )),
        Some(LPARAM(140 | (140 << 16))),
    );
}

fn measure(pins: usize) {
    desktop::workspace_window_fixture::with_private_input_desktop(move || unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = app();
        setup(&mut app, pins);
        let host = app.documents[0].window.0;
        let mut rect = RECT::default();
        GetWindowRect(host, &mut rect).unwrap();
        println!(
            "pin-repaint pins={pins} source=3840x2160 host={}x{} dpi={} scale={} border={} opacity={}",
            rect.right - rect.left,
            rect.bottom - rect.top,
            GetDpiForWindow(host),
            app.documents[0].state.canvas.borrow().viewport.scale,
            desktop::application::chrome::border_visible(&app.documents[0].state.chrome, host),
            app.documents[0].state.canvas.borrow().window_opacity
        );
        let mut zoom_growth = None;
        for mode in ["static", "edit", "zoom"] {
            let mut times = Vec::with_capacity(100);
            let mut wheel_dispatch = Vec::with_capacity(100);
            Canvas::take_zoom_snapshot_count();
            preview::SUBMITS.take();
            preview::DIRECT_FRAMES.take();
            let before = memory();
            let mut max_private = before.private;
            for i in 0..100 {
                let doc = &app.documents[i % pins];
                let host = doc.window.0;
                let direction = if (i / pins) % 2 == 0 { 1 } else { -1 };
                let start = Instant::now();
                if mode == "zoom" {
                    let scale = doc.state.canvas.borrow().viewport.scale;
                    wheel(host, -120 * direction);
                    // Report dispatch separately: settle includes deliberate idle time.
                    wheel_dispatch.push(start.elapsed().as_micros());
                    animation::settle(host, &doc.state);
                    assert_ne!(scale, doc.state.canvas.borrow().viewport.scale);
                } else {
                    if mode == "edit" {
                        doc.state
                            .canvas
                            .borrow_mut()
                            .editor
                            .translate(
                                0,
                                ImagePoint {
                                    x: 27. * direction as f32,
                                    y: 0.,
                                },
                            )
                            .unwrap();
                    }
                    SendMessageW(host, WM_PAINT, None, None);
                }
                times.push(start.elapsed().as_micros());
                assert!(
                    doc.state.error.borrow().is_none(),
                    "{mode} #{i}: {:?}",
                    doc.state.error.borrow()
                );
                assert!(
                    stationary::active(&doc.state) && preview::fresh(&doc.state),
                    "{mode} #{i}"
                );
                max_private = max_private.max(memory().private);
            }
            times.sort_unstable();
            let snapshots = Canvas::take_zoom_snapshot_count();
            let presents = preview::SUBMITS.take();
            let direct = preview::DIRECT_FRAMES.take();
            let peak = memory().peak_commit;
            let growth = peak - before.peak_commit;
            println!("pin-repaint pins={pins} mode={mode} steps=100 snapshots={snapshots} submits={presents} direct_framed={direct} p95_us={} max_sampled_private={max_private} process_peak_commit={peak} peak_growth={growth}", times[94]);
            if mode == "zoom" {
                wheel_dispatch.sort_unstable();
                println!(
                    "pin-repaint pins={pins} wheel_dispatch_p95_us={}",
                    wheel_dispatch[94]
                );
                zoom_growth = Some(growth);
            }
            if mode == "static" {
                assert_eq!((snapshots, presents), (0, 0));
            } else {
                assert!(presents >= 100);
            }
        }
        app.shutdown();
        // This cycle only shrinks and restores the edited pins. Leave room for
        // OS bookkeeping but catch another full 4K upload surviving a transition.
        let growth = zoom_growth.unwrap();
        assert!(growth < 3840 * 2160 * 4 / 2, "zoom added {growth} bytes");
    });
}

#[test]
fn parked_frame_reuse_requires_unchanged_pixels_geometry_and_presentation() {
    desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = desktop::Apartment::new().unwrap();
        let mut app = app();
        let mut c = desktop::edit_properties::redaction_output_tests::fixture(true);
        c.select_tool(Tool::Pan);
        c.software_renderer = true;
        c.selected = None;
        let state = State::new(c.image.clone(), true).unwrap();
        *state.canvas.borrow_mut() = c;
        app.add_state(state, false).unwrap();
        app.documents[1].show_content(SW_SHOWNOACTIVATE);
        app.sync_workspace_chrome(true);
        let doc = &app.documents[1];
        let host = doc.window.0;
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        let paint = || {
            preview::SUBMITS.take();
            Canvas::take_zoom_snapshot_count();
            SendMessageW(host, WM_PAINT, None, None);
            assert!(doc.state.error.borrow().is_none());
            assert!(stationary::active(&doc.state) && preview::fresh(&doc.state));
            (Canvas::take_zoom_snapshot_count(), preview::SUBMITS.take())
        };
        paint();
        assert_eq!(paint(), (0, 0));
        SendMessageW(host, WM_ACTIVATE, Some(WPARAM(WA_INACTIVE as usize)), None);
        paint();
        for activation in [WA_CLICKACTIVE, WA_INACTIVE] {
            SendMessageW(host, WM_ACTIVATE, Some(WPARAM(activation as usize)), None);
            assert_eq!(
                paint(),
                (1, 1),
                "changed accent must replace the parked frame"
            );
            assert_eq!(paint(), (0, 0));
        }
        for change in 0..8 {
            if change >= 6 {
                let message = [WM_DISPLAYCHANGE, WM_THEMECHANGED][change - 6];
                SendMessageW(host, message, None, None);
            } else {
                let mut c = doc.state.canvas.borrow_mut();
                match change {
                    0 => c.window_opacity = 0.6,
                    1 => c.viewport.origin.x += 1.,
                    2 => c.pixel_view.toggle_crisp(),
                    3 => doc.state.pin_locked.set(!doc.state.pin_locked.get()),
                    4 => {
                        let image = c.image.as_mut().unwrap();
                        image.pixels = image.pixels.to_vec().into();
                    }
                    _ => {
                        c.editor.translate(0, ImagePoint { x: 10., y: 0. }).unwrap();
                    }
                }
            }
            assert_eq!(paint(), (1, 1), "change {change}");
            assert_eq!(paint(), (0, 0));
        }

        // The live pixel grid requires the host renderer, not a cached zoom bitmap.
        doc.state.pin_locked.set(false);
        doc.state.canvas.borrow_mut().pixel_view.toggle_grid();
        SendMessageW(host, WM_PAINT, None, None);
        assert!(
            doc.state.error.borrow().is_none(),
            "{:?}",
            doc.state.error.borrow()
        );
        assert!(doc.state.canvas.borrow().pixel_view.show_grid);
        assert!(!stationary::active(&doc.state) && !preview::active(&doc.state));
        doc.state.canvas.borrow_mut().pixel_view.toggle_grid();
        SendMessageW(host, WM_ENTERSIZEMOVE, None, None);
        SendMessageW(host, WM_EXITSIZEMOVE, None, None);
        paint();
        assert_eq!(paint(), (0, 0));
        app.shutdown();
    });
}

#[test]
#[ignore = "manual 4K measurements; fresh test process"]
fn single_4k_pin_repaint() {
    measure(1);
}

#[test]
#[ignore = "manual 4K measurements; fresh test process"]
fn three_4k_pin_repaint() {
    measure(3);
}
