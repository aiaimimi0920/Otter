//! Real HWNDs on a private desktop; never move the user's cursor or switch displays.
use super::{
    preferences_layout::{place_near_anchor, Hit, WIN_H, WIN_W},
    preferences_theme::px,
    *,
};
use crate::{display_language::DisplayLanguage, ui_text};
use windows::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::Threading::*,
    UI::{
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

#[test]
fn preferences_anchor_places_dialog_near_tray_inside_work_area() {
    let work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    let (w, h, m) = (860, 580, 12);
    let (x, y) = place_near_anchor(POINT { x: 1840, y: 1030 }, work, w, h, m);
    assert!(x >= work.left + m && x + w <= work.right - m);
    assert!(y >= work.top + m && y + h <= work.bottom - m);
    assert!(
        x > 900 && y > 350,
        "expected near bottom-right tray, got ({x}, {y})"
    );
    let (tx, ty) = place_near_anchor(POINT { x: 40, y: 20 }, work, w, h, m);
    assert_eq!(tx, 16);
    assert_eq!(ty, 20 + m);
    let (cx, cy) = place_near_anchor(POINT { x: 5, y: 5 }, work, w, h, m);
    assert_eq!(cx, work.left + m);
    assert_eq!(cy, 5 + m);
}

fn draft() -> Draft {
    let mut draft = Draft {
        general: Default::default(),
        watermark: Default::default(),
        interactions: Default::default(),
        naming: Default::default(),
        cache: Default::default(),
        recycle: Default::default(),
        shortcuts: Default::default(),
        runtime_prefs: Default::default(),
        storage_stats: Default::default(),
        storage_clears: Default::default(),
        restart_for_update: None,
    };
    draft.runtime_prefs.auto_update = false;
    draft
}

unsafe fn resize(hwnd: HWND, dpi: u32, w: i32, h: i32) -> bool {
    let mut suggested = RECT::default();
    if GetWindowRect(hwnd, &mut suggested).is_err() {
        return false;
    }
    let wp = WPARAM((dpi | (dpi << 16)) as usize);
    let lp = LPARAM(std::ptr::from_ref(&suggested) as isize);
    let Some(size) = preferences_dpi::Resize::suggested(wp, lp, w, h) else {
        return false;
    };
    SendMessageW(hwnd, WM_DPICHANGED, Some(wp), Some(lp));
    let mut rc = RECT::default();
    let _ = UpdateWindow(hwnd);
    GetClientRect(hwnd, &mut rc).is_ok()
        && (rc.right, rc.bottom) == (px(size.dpi, w), px(size.dpi, h))
}

#[test]
fn preferences_bilingual_tabs_reflow_native_edits_and_fit_measured_fonts() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        struct Restore(DisplayLanguage);
        impl Drop for Restore {
            fn drop(&mut self) {
                ui_text::set_language(self.0)
            }
        }
        let _restore = Restore(ui_text::current_language());
        let (hwnd, mut host) =
            preferences_window::create_window(HWND::default(), Page::General, None, draft())
                .unwrap();
        let _guard = crate::desktop::Window(hwnd);
        let mut affinity = u32::MAX;
        GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
        assert_eq!(
            affinity, WDA_NONE.0,
            "PreferencesWindow must remain capturable during screenshots"
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        for language in [DisplayLanguage::English, DisplayLanguage::SimplifiedChinese] {
            ui_text::set_language(language);
            for requested in [96, 120, 144, 192] {
                assert!(resize(hwnd, requested, WIN_W, WIN_H));
                let mut client = RECT::default();
                GetClientRect(hwnd, &mut client).unwrap();
                for (i, page) in Page::TABS.into_iter().enumerate() {
                    host.handle_hit(hwnd, Hit::Tab(i), RECT::default());
                    let _ = UpdateWindow(hwnd);
                    let layout =
                        preferences_geometry::compute_layout(&host.state, client, host.dpi);
                    let rc = layout.rect_of(Hit::Tab(i)).unwrap();
                    let dc = GetDC(Some(hwnd));
                    let label = ui_text::text(page.tab_label_key());
                    let width = preferences_theme::measure_text(dc, host.fonts.bold, label);
                    let _ = ReleaseDC(Some(hwnd), dc);
                    assert!(
                        width > 0 && width <= rc.right - rc.left,
                        "{label} @ {requested}: {width} vs {rc:?}"
                    );
                    for ep in layout.edits.iter().filter(|e| e.visible) {
                        let edit = host.edits[ep.slot as usize];
                        let mut rect = RECT::default();
                        GetWindowRect(edit, &mut rect).unwrap();
                        let mut origin = POINT::default();
                        assert!(ClientToScreen(hwnd, &mut origin).as_bool());
                        assert_eq!(
                            (
                                rect.left - origin.x,
                                rect.top - origin.y,
                                rect.right - origin.x,
                                rect.bottom - origin.y
                            ),
                            (
                                ep.edit_rc.left,
                                ep.edit_rc.top,
                                ep.edit_rc.right,
                                ep.edit_rc.bottom
                            )
                        );
                        let font = SendMessageW(edit, WM_GETFONT, None, None).0;
                        assert!(
                            font != 0
                                && [host.fonts.body.0 as isize, host.fonts.mono.0 as isize]
                                    .contains(&font)
                        );
                    }
                }
            }
        }
    });
}

const DRIVE: u32 = WM_APP + 631;

unsafe extern "system" fn drive(
    owner: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if msg != DRIVE {
        return DefSubclassProc(owner, msg, wp, lp);
    }
    if wp.0 != 0 {
        SendMessageW(owner, wp.0 as u32, None, None);
    }
    LRESULT(0)
}

unsafe fn cycle(dpi: u32) {
    let (hwnd, mut host) =
        preferences_window::create_window(HWND::default(), Page::General, None, draft()).unwrap();
    let guard = crate::desktop::Window(hwnd);
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    assert!(resize(hwnd, dpi, WIN_W, WIN_H));
    assert!(GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null());
    for watermark in [false, true] {
        if watermark {
            let sheet = preferences_watermark_modal::Sheet::open(hwnd, &host.state.draft.watermark)
                .unwrap();
            let child = sheet.hwnd();
            assert!(!IsWindowEnabled(hwnd).as_bool());
            assert!(resize(child, dpi, 620, 524));
            use preferences_watermark_modal_layout::{WHit, WLayout};
            let ptr = GetWindowLongPtrW(child, GWLP_USERDATA)
                as *mut preferences_watermark_modal::ModalHost;
            assert!(!ptr.is_null());
            let mut rc = RECT::default();
            let _ = GetClientRect(child, &mut rc);
            for i in [1, 2, 0] {
                let layout = WLayout::compute((*ptr).tab, &(*ptr).mark, rc, (*ptr).dpi);
                let r = layout.rect_of(WHit::Tab(i)).unwrap();
                let xy = ((r.top + r.bottom) / 2) << 16 | ((r.left + r.right) / 2);
                SendMessageW(child, WM_LBUTTONDOWN, None, Some(LPARAM(xy as isize)));
                let _ = UpdateWindow(child);
                assert_eq!((*ptr).tab, i as u8);
            }
            SendMessageW(child, WM_CLOSE, None, None);
            assert!(sheet.is_done());
            drop(sheet);
            assert!(!IsWindow(Some(child)).as_bool());
        } else {
            let sheet = preferences_beautify_modal::Sheet::open(
                hwnd,
                &host.state.draft.general.beautify_presets,
            )
            .unwrap();
            let child = sheet.hwnd();
            assert!(!IsWindowEnabled(hwnd).as_bool());
            assert!(resize(child, dpi, 580, 546));
            SendMessageW(child, WM_CLOSE, None, None);
            assert!(sheet.is_done());
            drop(sheet);
            assert!(!IsWindow(Some(child)).as_bool());
        }
        assert!(IsWindowEnabled(hwnd).as_bool());
    }
    let rc = RECT {
        left: 40,
        top: 60,
        right: 250,
        bottom: 95,
    };
    let child = host.edits[0];
    for key in [VK_ESCAPE, VK_RETURN] {
        PostMessageW(
            Some(child),
            WM_MOUSEWHEEL,
            WPARAM((-120i16 as u16 as usize) << 16),
            LPARAM(0),
        )
        .unwrap();
        PostMessageW(Some(child), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0)).unwrap();
        assert!(preferences_selects::run(hwnd, &mut *host, Hit::LangSelect, rc).is_none());
        assert_eq!(
            host.state.draft.general.language == DisplayLanguage::English,
            key == VK_RETURN
        );
        assert!(host.state.open_select.is_none() && host.menu.is_none());
    }
    PostMessageW(Some(child), WM_LBUTTONDOWN, WPARAM(0), LPARAM(3)).unwrap();
    let click = preferences_selects::run(hwnd, &mut *host, Hit::LangSelect, rc).unwrap();
    assert_eq!(
        (click.hwnd, click.message, click.lParam.0),
        (child, WM_LBUTTONDOWN, 3)
    );
    assert!(SetWindowSubclass(hwnd, Some(drive), 1, 0).as_bool());
    for event in [WM_CANCELMODE, WM_CLOSE] {
        PostMessageW(Some(hwnd), DRIVE, WPARAM(event as usize), LPARAM(0)).unwrap();
        PostMessageW(
            Some(hwnd),
            WM_KEYDOWN,
            WPARAM(VK_DOWN.0 as usize),
            LPARAM(0),
        )
        .unwrap();
        PostMessageW(
            Some(hwnd),
            WM_KEYDOWN,
            WPARAM(VK_RETURN.0 as usize),
            LPARAM(0),
        )
        .unwrap();
        let _ = preferences_selects::run(hwnd, &mut *host, Hit::LangSelect, rc);
        assert_eq!(host.state.done, event == WM_CLOSE);
        assert!(host.state.draft.general.language == DisplayLanguage::English);
        let mut pending = MSG::default();
        assert!(
            PeekMessageW(&mut pending, Some(hwnd), WM_KEYDOWN, WM_KEYDOWN, PM_REMOVE).as_bool()
        );
        assert_eq!(pending.wParam.0, VK_DOWN.0 as usize);
        assert!(
            PeekMessageW(&mut pending, Some(hwnd), WM_KEYDOWN, WM_KEYDOWN, PM_REMOVE).as_bool()
        );
    }
    let _ = RemoveWindowSubclass(hwnd, Some(drive), 1);
    drop(guard);
    assert!(!host.alive.load(std::sync::atomic::Ordering::Acquire));
    assert!(host.edits.iter().all(|&e| !IsWindow(Some(e)).as_bool()));
    assert!(!IsWindow(Some(hwnd)).as_bool());
}

#[test]
fn preferences_modal_dropdown_reentrancy_dpi_and_hwnd_resources_stay_bounded() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let sample = || {
            (
                GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS),
                GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS),
            )
        };
        let dpis = [96, 120, 144, 192];
        for dpi in dpis {
            cycle(dpi);
        }
        let baseline = sample();
        let count = std::env::var("OTTER_TEST_WINDOW_CYCLES")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(8)
            .clamp(8, 2000);
        for i in 0..count {
            cycle(dpis[i % 4]);
        }
        let after = sample();
        eprintln!("{count} preferences cycles: GDI/USER {baseline:?} -> {after:?}");
        assert!(after.0 <= baseline.0 + 3 && after.1 <= baseline.1 + 3);
    });
}
