//! Drive both real export modals (Export + 3-tab Watermark Settings) on a private desktop.
//! Verifies profile-scoped chrome, capture exclusion, visible outline contrast and blind watermark extraction.
use super::*;
use crate::desktop::image::Image;
use windows::core::w;

unsafe fn modal(tid: u32, owner: isize) -> HWND {
    unsafe extern "system" fn find(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let (owner, out) = &mut *(lp.0 as *mut (isize, HWND));
        if GetWindow(h, GW_OWNER).is_ok_and(|w| w.0 as isize == *owner)
            && IsWindowVisible(h).as_bool()
        {
            *out = h;
            return false.into();
        }
        true.into()
    }
    for _ in 0..500 {
        let mut state = (owner, HWND::default());
        let _ = EnumThreadWindows(tid, Some(find), LPARAM(&mut state as *mut _ as isize));
        if !state.1.is_invalid() {
            return state.1;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("owned modal did not appear");
}

struct Guard(HWND);
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let _ = PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

unsafe fn drive(tid: u32, owner: isize, pass: usize) {
    let dialog = modal(tid, owner);
    let _outer = Guard(dialog);

    // Open the 3-tab Watermark Settings modal via WM_CONFIG_BTN (334).
    PostMessageW(
        Some(dialog),
        WM_COMMAND,
        WPARAM(layout::WM_CONFIG_BTN as usize),
        LPARAM(0),
    )
    .unwrap();
    let h = modal(tid, dialog.0 as isize);
    let _inner = Guard(h);
    if pass == 0 {
        for (window, name) in [(dialog, "export"), (h, "watermark")] {
            print_owned_modal(window, name);
        }
    }
    assert!(
        GetDlgItem(Some(h), 20).is_err(),
        "global settings belong to Loom"
    );
    let mut outer = RECT::default();
    GetWindowRect(h, &mut outer).unwrap();
    for id in [1, 2, 10, 11, 16, 17, 18, 19, 21, 22, 23, 501, 502, 503] {
        let mut r = RECT::default();
        GetWindowRect(GetDlgItem(Some(h), id).unwrap(), &mut r).unwrap();
        assert!(
            r.left >= outer.left && r.right <= outer.right && r.bottom <= outer.bottom,
            "clipped field {id}"
        );
    }

    for window in [dialog, h] {
        assert!(!read_field(window, 350).is_empty(), "custom title");
        assert_ne!(
            GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION.0,
            WS_CAPTION.0
        );
        let mut affinity = WINDOW_DISPLAY_AFFINITY::default();
        GetWindowDisplayAffinity(window, &mut affinity.0).unwrap();
        assert_eq!(
            affinity,
            if window == dialog {
                WDA_NONE
            } else {
                WDA_EXCLUDEFROMCAPTURE
            }
        );

        use windows::Win32::Graphics::Gdi::*;
        let prop = w!("Otter.Export.Light");
        let previous = RemovePropW(window, prop).ok();
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        let btn = GetDlgItem(Some(window), 2).unwrap();
        let mut rect = RECT::default();
        GetClientRect(btn, &mut rect).unwrap();
        let bmp = CreateBitmap(rect.right, rect.bottom, 1, 32, None);
        assert!(!bmp.is_invalid());
        let saved = SelectObject(dc, bmp.into());
        use windows::Win32::UI::Controls::*;
        let mut item = DRAWITEMSTRUCT {
            CtlType: ODT_BUTTON,
            CtlID: 2,
            hwndItem: btn,
            hDC: dc,
            rcItem: rect,
            ..Default::default()
        };
        let sample = |item: &DRAWITEMSTRUCT, (x, y)| {
            SendMessageW(
                window,
                WM_DRAWITEM,
                Some(WPARAM(2)),
                Some(LPARAM(item as *const _ as isize)),
            );
            GetPixel(dc, x, y)
        };
        // Sample the export outer ring and compact watermark border separately.
        use neuro_mini_ui::theme::{Density, Graphite, Metrics};
        let outer = window == dialog;
        let theme = if pass == 1 {
            Graphite::Light
        } else {
            Graphite::Dark
        };
        let m = Metrics::new(
            windows::Win32::UI::HiDpi::GetDpiForWindow(btn),
            Density::Normal,
        );
        let (face, ring) = if outer {
            (
                (m.focus_margin + 3 * m.border, rect.bottom / 2),
                (rect.right / 2, m.focus_margin - 1),
            )
        } else {
            ((rect.right / 2, 3 * m.border), (rect.right / 2, 0))
        };
        let color = crate::desktop::dialog_controls::color;
        let colors = theme.colors();
        SendMessageW(btn, WM_MOUSELEAVE, None, None);
        let normal = sample(&item, face);
        let unfocused = sample(&item, ring);
        item.itemState = ODS_HOTLIGHT;
        let hover = sample(&item, face);
        assert_ne!(hover, normal, "hover must repaint on {window:?}");
        assert_eq!(normal, color(colors.control));
        assert_eq!(hover, color(colors.hot));
        item.itemState = ODS_SELECTED;
        assert_eq!(sample(&item, face), color(colors.down));
        SendMessageW(btn, WM_MOUSELEAVE, None, None);
        item.itemState = ODS_FOCUS;
        let focused = sample(&item, ring);
        assert_ne!(focused, normal, "keyboard focus ring");
        assert_ne!(focused, unfocused, "focus must change the button border");
        use neuro_mini_ui::theme::{Face, Interaction};
        let ring_ink = theme
            .style(Face::Secondary, Interaction::Idle, true)
            .focus
            .unwrap()
            .0;
        assert_eq!(focused, color(ring_ink));
        if outer {
            assert_eq!(unfocused, color(colors.panel));
        }
        if !outer {
            let edit = GetDlgItem(Some(window), 11).unwrap();
            // The margin is non-client; WM_PRINTCLIENT alone only tests the text area.
            SendMessageW(
                edit,
                WM_PRINT,
                Some(WPARAM(dc.0 as _)),
                Some(LPARAM(PRF_NONCLIENT as isize)),
            );
            assert_eq!(
                GetPixel(dc, 0, 0),
                color(colors.panel),
                "field corners must blend with the card"
            );
        }
        for light in [false, true] {
            if light {
                SetPropW(window, prop, Some(HANDLE(1usize as *mut _))).unwrap();
            }
            SendMessageW(window, WM_ERASEBKGND, Some(WPARAM(dc.0 as _)), None);
            assert_eq!(
                GetPixel(dc, 0, 0),
                color(colors.edge),
                "modal outer frame must use crisp right-angle corners"
            );
            assert_eq!(GetPixel(dc, 5, 5), color(colors.panel));
            item.itemState = ODS_DISABLED;
            assert_eq!(sample(&item, face), color(colors.low));
            let _ = RemovePropW(window, prop);
        }
        SelectObject(dc, saved);
        assert!(DeleteObject(bmp.into()).as_bool());
        let ink = |msg, target: HWND| {
            SendMessageW(
                window,
                msg,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(target.0 as isize)),
            );
            GetTextColor(dc)
        };
        let title_hwnd = GetDlgItem(Some(window), 350).unwrap();
        let dark = ink(WM_CTLCOLORSTATIC, title_hwnd);
        let dark_list = ink(WM_CTLCOLORLISTBOX, HWND::default());
        SetPropW(window, prop, Some(HANDLE(1usize as *mut _))).unwrap();
        let light = ink(WM_CTLCOLORSTATIC, title_hwnd);
        let light_list = ink(WM_CTLCOLORLISTBOX, HWND::default());
        let _ = RemovePropW(window, prop);
        if let Some(previous) = previous {
            SetPropW(window, prop, Some(previous)).unwrap();
        }
        assert!(DeleteDC(dc).as_bool());
        assert_eq!(light, dark, "the export page ignores obsolete light flags");
        assert_eq!(light_list, dark_list);
    }

    if pass == 0 {
        // Enable visible watermark + validate invalid step rejection.
        SendDlgItemMessageW(h, 10, BM_CLICK, WPARAM(0), LPARAM(0));
        label(h, 11, "{sourceApp}").unwrap();
        label(h, 14, "12").unwrap(); // invalid step X (< 48)
        SendMessageW(h, WM_COMMAND, Some(WPARAM(1)), None);
        assert_eq!(read_field(h, 19), crate::ui_text::text("watermark-invalid"));
        label(h, 14, "196").unwrap();

        SendDlgItemMessageW(h, 60, BM_CLICK, WPARAM(0), LPARAM(0));
        print_owned_modal(h, "watermark-tile");
        SendDlgItemMessageW(h, 64, BM_CLICK, WPARAM(0), LPARAM(0));
        SendDlgItemMessageW(h, 502, BM_CLICK, WPARAM(0), LPARAM(0));
        assert!(IsWindowVisible(GetDlgItem(Some(h), 510).unwrap()).as_bool());
        SendDlgItemMessageW(h, 510, BM_CLICK, WPARAM(0), LPARAM(0));
        label(h, 514, "OtterBlind|{sourceApp}").unwrap();
        SendDlgItemMessageW(h, 521, BM_CLICK, WPARAM(0), LPARAM(0)); // ×32 Lens
        let started = std::time::Instant::now();
        let expected = crate::ui_text::format(
            "watermark-lens-check",
            &[
                ("alg", "DCT".into()),
                ("payload", "OtterBlind|SYNTHETIC".into()),
            ],
        );
        loop {
            let status = read_field(h, 524);
            if status == expected {
                break;
            }
            assert!(
                started.elapsed() < std::time::Duration::from_secs(8),
                "expected verified preview: {status}"
            );
            std::thread::yield_now();
        }
        assert!(read_field(h, 525).contains("dB"));
        print_owned_modal(h, "watermark-invisible");
        SendDlgItemMessageW(h, 503, BM_CLICK, WPARAM(0), LPARAM(0));
        print_owned_modal(h, "watermark-detector");
    } else {
        if pass == 1 {
            print_owned_modal(dialog, "zh-export");
            print_owned_modal(h, "zh-watermark");
            SendDlgItemMessageW(h, 60, BM_CLICK, WPARAM(0), LPARAM(0));
            print_owned_modal(h, "zh-watermark-tile");
            SendDlgItemMessageW(h, 502, BM_CLICK, WPARAM(0), LPARAM(0));
            print_owned_modal(h, "zh-watermark-invisible");
            SendDlgItemMessageW(h, 503, BM_CLICK, WPARAM(0), LPARAM(0));
            print_owned_modal(h, "zh-watermark-detector");
        }
        assert_eq!(read_field(h, 11), "Otter");
        label(h, 11, "unsaved").unwrap();
        if pass == 2 {
            label(h, 11, "CANCELLED DRAFT").unwrap();
            SendDlgItemMessageW(h, 10, BM_CLICK, WPARAM(0), LPARAM(0));
        }
    }
    SendMessageW(
        h,
        WM_COMMAND,
        Some(WPARAM(if pass == 1 { 2 } else { 1 })),
        None,
    );
    SendMessageW(
        dialog,
        WM_COMMAND,
        Some(WPARAM(if pass == 0 { 1 } else { 2 })),
        None,
    );
}

unsafe fn print_owned_modal(h: HWND, name: &str) {
    use neuro_mini_ui::theme::Graphite;
    let t = if name.starts_with("zh-") {
        Graphite::Light
    } else {
        Graphite::Dark
    };
    crate::desktop::modal_bitmap_fixture::print_with_surface(h, name, t.colors().background);
}

#[test]
fn watermark_native_export_restores_pattern_and_outlines_black_and_white() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _apt = crate::desktop::Apartment::new().unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join(".tmp")
            .join(format!("wm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("STATIC"),
            w!("synthetic"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let tid = windows::Win32::System::Threading::GetCurrentThreadId();
        let raw = owner.0 as isize;
        for pass in 0..3 {
            use neuro_mini_ui::theme::Preference as Mode;
            let profile = crate::desktop::application::appearance::Shared::default();
            let mut doc = crate::app_settings_document::Document::default();
            doc.set_ui_theme(if pass == 1 { Mode::Light } else { Mode::Dark })
                .unwrap();
            profile.install_startup_tool_profiles(&doc);
            let mut pixels = Vec::new();
            for _ in 0..96 {
                for x in 0..192 {
                    // Use [16..240] stripe contrast so QIM mid-band DCT modulation never saturates!
                    let v = if x % 16 < 8 { 16 } else { 240 };
                    pixels.extend([v, v, v, 255]);
                }
            }
            let source = Source {
                image: Image {
                    width: 192,
                    height: 96,
                    pixels: pixels.into(),
                },
                editor: Default::default(),
                style: Default::default(),
                opacity: 1.,
            };
            let prev_lang = crate::ui_text::current_language();
            if pass == 1 && std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR").is_some() {
                crate::ui_text::set_language(crate::ui_text::DisplayLanguage::SimplifiedChinese);
            }
            let pref = preference::Preference::load(Some(&root)).unwrap();
            let worker = std::thread::spawn(move || drive(tid, raw, pass));
            let calls = std::cell::Cell::new(0);
            let picked = choose_remembered(
                owner,
                source,
                "mark".into(),
                root.clone(),
                &pref,
                &|| {
                    calls.set(calls.get() + 1);
                    Some("SYNTHETIC".into())
                },
                None,
                Some(&profile),
                None,
            );
            crate::ui_text::set_language(prev_lang);
            let picked = picked.unwrap();
            worker.join().unwrap();
            assert_eq!(calls.get(), usize::from(pass == 0));
            if pass != 0 {
                assert!(picked.is_none());
                continue;
            }
            let choice = picked.unwrap();
            assert_eq!(choice.path.parent(), Some(root.as_path()));
            let path = choice.path.clone();
            choice.commit().unwrap();
            let image = crate::desktop::export::decode_png(std::fs::read(&path).unwrap());
            let (mut light, mut dark) = (0, 0);
            for (i, p) in image.pixels.chunks_exact(4).enumerate() {
                let x = i % 192;
                let y = i / 192;
                if y < 40 {
                    let expected = if x % 16 < 8 { 16i32 } else { 240i32 };
                    assert!(
                        (i32::from(p[0]) - expected).abs() <= 24,
                        "blind watermark should remain imperceptible at ({x},{y}): got {}",
                        p[0]
                    );
                    continue;
                }
                if x % 16 < 8 && p[0] > 145 {
                    light += 1;
                }
                if x % 16 >= 8 && p[0] < 110 {
                    dark += 1;
                }
            }
            assert!(
                light > 30 && dark > 30,
                "fill on black={light}, outline on white={dark}"
            );

            // Verify blind extraction recovers the exact invisible watermark payload!
            use crate::desktop::watermark_detector::{Input, Job};
            let mut worker = Job::start(Input::File(path.clone()), String::new()).unwrap();
            let started = std::time::Instant::now();
            let detected = loop {
                if let Some(result) = worker.poll() {
                    break result.unwrap().expect("expected blind invisible watermark");
                }
                assert!(started.elapsed() < std::time::Duration::from_secs(8));
                std::thread::yield_now();
            };
            assert_eq!(detected.payload, "OtterBlind|SYNTHETIC");
            assert_eq!(
                detected.algorithm,
                otter_core::invisible_watermark::Algorithm::Dct
            );

            assert!(!root.join("static-export-policy.json").exists());
            std::fs::write(
                root.join("static-export-policy.json"),
                br#"{"watermark":true}"#,
            )
            .unwrap();
        }
        assert_eq!(
            preference::Preference::load(Some(&root))
                .unwrap()
                .mark
                .pattern,
            "Otter"
        );
        assert!(
            preference::Preference::load(Some(&root))
                .unwrap()
                .mark
                .enabled
        );
        DestroyWindow(owner).unwrap();
        std::fs::remove_dir_all(root).unwrap();
    });
}
