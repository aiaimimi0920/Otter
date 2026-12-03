//! Drive both real export modals on a private desktop. Use only synthetic
//! pixels and a unique local profile; never populate the system clipboard.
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
unsafe fn check_combo_theme(
    modal: HWND,
    combo_id: i32,
    blur_id: i32,
    dc: windows::Win32::Graphics::Gdi::HDC,
) {
    use windows::Win32::Graphics::Gdi::GetPixel;
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    let prop = w!("Otter.Export.Light");
    let previous = RemovePropW(modal, prop).ok();
    let combo = GetDlgItem(Some(modal), combo_id).unwrap();
    let blur = GetDlgItem(Some(modal), blur_id).unwrap();
    for light in [false, true] {
        if light {
            SetPropW(modal, prop, Some(HANDLE(1usize as *mut _))).unwrap();
        }
        let palette = crate::desktop::dialog_controls::skin::palette(modal);
        let color = crate::desktop::dialog_controls::color;
        let _ = EnableWindow(combo, true);
        SendMessageW(
            modal,
            WM_NEXTDLGCTL,
            Some(WPARAM(combo.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(
            combo,
            WM_PRINTCLIENT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(4 | 16)),
        );
        assert_eq!(
            GetPixel(dc, 0, 0),
            color(palette.signal),
            "focused combo border (id={combo_id}, light={light})"
        );
        assert_eq!(
            GetPixel(dc, 1, 1),
            color(palette.control),
            "combo chrome fill (id={combo_id}, light={light})"
        );
        SendMessageW(
            modal,
            WM_NEXTDLGCTL,
            Some(WPARAM(blur.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(
            combo,
            WM_PRINTCLIENT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(4 | 16)),
        );
        assert_eq!(
            GetPixel(dc, 0, 0),
            color(palette.muted),
            "blurred combo border (id={combo_id}, light={light})"
        );
        let _ = EnableWindow(combo, false);
        SendMessageW(
            combo,
            WM_PRINTCLIENT,
            Some(WPARAM(dc.0 as usize)),
            Some(LPARAM(4 | 16)),
        );
        assert_eq!(
            GetPixel(dc, 0, 0),
            color(palette.muted),
            "disabled combo border (id={combo_id}, light={light})"
        );
        let _ = EnableWindow(combo, true);
        let _ = RemovePropW(modal, prop);
    }
    if let Some(previous) = previous {
        SetPropW(modal, prop, Some(previous)).unwrap();
    }
}
unsafe fn drive(tid: u32, owner: isize, pass: usize) {
    let dialog = modal(tid, owner);
    let _outer = Guard(dialog);
    {
        use windows::Win32::Graphics::Gdi::*;
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        let bmp = CreateBitmap(120, 24, 1, 32, None);
        assert!(!bmp.is_invalid());
        let saved = SelectObject(dc, bmp.into());
        check_combo_theme(dialog, 303, 2, dc);
        SelectObject(dc, saved);
        assert!(DeleteObject(bmp.into()).as_bool());
        assert!(DeleteDC(dc).as_bool());
    }
    PostMessageW(Some(dialog), WM_COMMAND, WPARAM(330), LPARAM(0)).unwrap();
    let h = modal(tid, dialog.0 as isize);
    let _inner = Guard(h);
    if pass == 0 {
        for (window, name) in [(dialog, "export"), (h, "watermark")] {
            print_owned_modal(window, name);
        }
    }
    let bounds = |id| {
        let mut r = RECT::default();
        GetWindowRect(GetDlgItem(Some(h), id).unwrap(), &mut r).unwrap();
        r
    };
    let preview = bounds(21);
    let common = bounds(18);
    let tile = bounds(13);
    assert!(common.bottom <= tile.top && common.right < preview.left);
    assert!(preview.bottom < bounds(1).top && bounds(20).right < bounds(1).left);
    let mut outer = RECT::default();
    GetWindowRect(h, &mut outer).unwrap();
    for id in [1, 2, 10, 11, 12, 16, 17, 18, 19, 20, 21, 22] {
        let r = bounds(id);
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
        // Exercise each real modal's color handler with a private memory DC.
        // Set only the dialog's theme property, never the OS preference.
        use windows::Win32::Graphics::Gdi::*;
        let prop = w!("Otter.Export.Light");
        let previous = RemovePropW(window, prop).ok();
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        // Ask the real dialog to draw its own button into a private bitmap.
        // Only the child HWND receives hover messages; never move the cursor.
        let bmp = CreateBitmap(80, 20, 1, 32, None);
        assert!(!bmp.is_invalid());
        let saved = SelectObject(dc, bmp.into());
        let btn = GetDlgItem(Some(window), 2).unwrap();
        use windows::Win32::UI::Controls::*;
        let mut item = DRAWITEMSTRUCT {
            CtlType: ODT_BUTTON,
            CtlID: 2,
            hwndItem: btn,
            hDC: dc,
            rcItem: RECT {
                left: 0,
                top: 0,
                right: 80,
                bottom: 20,
            },
            ..Default::default()
        };
        let sample = |item: &DRAWITEMSTRUCT, x| {
            SendMessageW(
                window,
                WM_DRAWITEM,
                Some(WPARAM(2)),
                Some(LPARAM(item as *const _ as isize)),
            );
            GetPixel(dc, x, 1)
        };
        SendMessageW(btn, WM_MOUSELEAVE, None, None);
        let normal = sample(&item, 2);
        item.itemState = ODS_HOTLIGHT;
        assert_ne!(sample(&item, 2), normal, "hover must repaint on {window:?}");
        SendMessageW(btn, WM_MOUSELEAVE, None, None);
        item.itemState = ODS_FOCUS;
        assert_ne!(sample(&item, 0), normal, "keyboard focus ring");
        for light in [false, true] {
            if light {
                SetPropW(window, prop, Some(HANDLE(1usize as *mut _))).unwrap();
            }
            let palette = crate::desktop::dialog_controls::skin::palette(window);
            let color = crate::desktop::dialog_controls::color;
            SendMessageW(window, WM_ERASEBKGND, Some(WPARAM(dc.0 as _)), None);
            assert_eq!(
                GetPixel(dc, 5, 5),
                color(neuro_mini_ui::Palette::default().surface)
            );
            if window == dialog {
                let slider = GetDlgItem(Some(window), 313).unwrap();
                SendMessageW(
                    slider,
                    WM_PRINTCLIENT,
                    Some(WPARAM(dc.0 as _)),
                    Some(LPARAM(4)),
                );
                assert_eq!(GetPixel(dc, 2, 2), color(palette.surface));
                let combo = GetDlgItem(Some(window), 303).unwrap();
                let edit = FindWindowExW(Some(combo), None, w!("EDIT"), None).unwrap();
                SendMessageW(
                    combo,
                    WM_CTLCOLOREDIT,
                    Some(WPARAM(dc.0 as _)),
                    Some(LPARAM(edit.0 as _)),
                );
                assert_eq!(GetBkColor(dc), color(palette.control));
                assert_eq!(GetTextColor(dc), color(palette.text));
                SendMessageW(
                    combo,
                    WM_PRINTCLIENT,
                    Some(WPARAM(dc.0 as _)),
                    Some(LPARAM(4 | 16)),
                );
                assert_eq!(GetPixel(dc, 1, 1), color(palette.control));
                assert_eq!(GetPixel(dc, 0, 0), color(palette.muted));
            }
            item.itemState = ODS_DISABLED;
            assert_eq!(sample(&item, 2), color(palette.control));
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
        if window == h {
            let bmp2 = CreateBitmap(120, 24, 1, 32, None);
            assert!(!bmp2.is_invalid());
            let saved2 = SelectObject(dc, bmp2.into());
            check_combo_theme(h, 12, 2, dc);
            SelectObject(dc, saved2);
            assert!(DeleteObject(bmp2.into()).as_bool());
        }
        assert!(DeleteDC(dc).as_bool());
        assert_eq!(light, dark, "the export page uses the toolbar theme");
        assert_eq!(light_list, dark_list);
    }
    let combo = GetDlgItem(Some(h), 12).unwrap();
    assert_ne!(
        GetWindowLongW(combo, GWL_STYLE) as u32 & CBS_OWNERDRAWFIXED as u32,
        0
    );
    let old = SendMessageW(combo, CB_GETCURSEL, None, None);
    SendMessageW(combo, WM_KEYDOWN, Some(WPARAM(0x23)), None); // End
    assert_eq!(SendMessageW(combo, CB_GETCURSEL, None, None).0, 5);
    SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(old.0 as usize)), None);
    let mut affinity = WINDOW_DISPLAY_AFFINITY::default();
    GetWindowDisplayAffinity(h, &mut affinity.0).unwrap();
    assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE);
    if pass == 0 {
        assert_eq!(
            read_field(h, 10),
            crate::ui_text::text("watermark-inactive")
        );
        SendDlgItemMessageW(h, 10, BM_CLICK, WPARAM(0), LPARAM(0));
        label(h, 11, "{sourceApp}").unwrap();
        label(h, 18, "81").unwrap();
        SendMessageW(h, WM_COMMAND, Some(WPARAM(1)), None);
        assert_eq!(read_field(h, 19), crate::ui_text::text("watermark-invalid"));
        label(h, 18, "80").unwrap();
    } else {
        assert_eq!(read_field(h, 11), "Otter");
        assert_eq!(read_field(h, 18), "65");
        assert_eq!(read_field(h, 10), crate::ui_text::text("watermark-active"));
        label(h, 11, "unsaved").unwrap();
        if pass == 2 {
            label(h, 11, "SYNTHETIC DEFAULT").unwrap();
            SendDlgItemMessageW(h, 10, BM_CLICK, WPARAM(0), LPARAM(0));
            SendDlgItemMessageW(h, 20, BM_CLICK, WPARAM(0), LPARAM(0));
            assert_eq!(
                read_field(h, 19),
                crate::ui_text::text("watermark-default-saved")
            );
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

// Print the two fixture-owned clients, not the desktop or anything behind them.
unsafe fn print_owned_modal(h: HWND, name: &str) {
    use windows::Win32::Graphics::Gdi::*;
    let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") else {
        return;
    };
    let mut r = RECT::default();
    GetClientRect(h, &mut r).unwrap();
    assert!((1..=4096).contains(&r.right) && (1..=4096).contains(&r.bottom));
    let dc = CreateCompatibleDC(None);
    assert!(!dc.is_invalid());
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: r.right,
            biHeight: -r.bottom,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    let bmp = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
    let old = SelectObject(dc, bmp.into());
    SendMessageW(
        h,
        WM_PRINT,
        Some(WPARAM(dc.0 as usize)),
        Some(LPARAM(4 | 8 | 16)),
    );
    GdiFlush().ok().unwrap();
    let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), (r.right * r.bottom * 4) as usize);
    let rgb: Vec<_> = bytes
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    SelectObject(dc, old);
    assert!(DeleteObject(bmp.into()).as_bool() && DeleteDC(dc).as_bool());
    let file =
        std::fs::File::create_new(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut png = png::Encoder::new(file, r.right as u32, r.bottom as u32);
    png.set_color(png::ColorType::Rgb);
    png.write_header().unwrap().write_image_data(&rgb).unwrap();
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
        std::fs::create_dir(&root).unwrap();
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
            let mut pixels = Vec::new();
            for _ in 0..96 {
                for x in 0..192 {
                    let v = if x % 16 < 8 { 0 } else { 255 };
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
            let pref = preference::Preference::load(Some(&root)).unwrap();
            let worker = std::thread::spawn(move || drive(tid, raw, pass));
            let calls = std::cell::Cell::new(0);
            let picked = choose(owner, source, "mark".into(), root.clone(), &pref, &|| {
                calls.set(calls.get() + 1);
                Some("SYNTHETIC".into())
            })
            .unwrap();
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
            let image = crate::desktop::export::decode_png(std::fs::read(path).unwrap());
            let (mut light, mut dark) = (0, 0);
            for (i, p) in image.pixels.chunks_exact(4).enumerate() {
                let x = i % 192;
                let y = i / 192;
                if y < 40 {
                    assert_eq!(p[0], if x % 16 < 8 { 0 } else { 255 });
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
            assert!(!root.join("static-export-policy.json").exists());
            preference::Preference::load(Some(&root))
                .unwrap()
                .set_global(true)
                .unwrap();
        }
        assert_eq!(
            preference::Preference::load(Some(&root))
                .unwrap()
                .mark
                .pattern,
            "SYNTHETIC DEFAULT"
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
