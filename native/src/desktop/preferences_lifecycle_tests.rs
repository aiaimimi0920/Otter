//! Real HWNDs on a private desktop; never move the user's cursor or switch displays.

#[path = "preferences_page_matrix_tests.rs"]
mod pages;
#[path = "preferences_result_tests.rs"]
mod results;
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
    assert!(x > 900 && y > 350, "unexpected tray position: ({x}, {y})");
    let (tx, ty) = place_near_anchor(POINT { x: 40, y: 20 }, work, w, h, m);
    assert_eq!((tx, ty), (16, 20 + m));
    let (cx, cy) = place_near_anchor(POINT { x: 5, y: 5 }, work, w, h, m);
    assert_eq!((cx, cy), (work.left + m, 5 + m));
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
        restart_for_update: None,
    };
    draft.runtime_prefs.auto_update = false;
    draft
}

// The monitor work area can cap WM_DPICHANGED. Sample the verified client at that fitted DPI.
unsafe fn resize(hwnd: HWND, dpi: u32, w: i32, h: i32) -> u32 {
    let mut suggested = RECT::default();
    GetWindowRect(hwnd, &mut suggested).unwrap();
    let wp = WPARAM((dpi | (dpi << 16)) as usize);
    let lp = LPARAM(std::ptr::from_ref(&suggested) as isize);
    let size = preferences_dpi::Resize::suggested(wp, lp, w, h).expect("monitor work area");
    SendMessageW(hwnd, WM_DPICHANGED, Some(wp), Some(lp));
    let mut rc = RECT::default();
    let _ = UpdateWindow(hwnd);
    GetClientRect(hwnd, &mut rc).unwrap();
    assert_eq!(
        (rc.right, rc.bottom),
        (px(size.dpi, w), px(size.dpi, h)),
        "requested {dpi}, fitted {}",
        size.dpi
    );
    size.dpi
}

struct Restore(DisplayLanguage);
impl Drop for Restore {
    fn drop(&mut self) {
        ui_text::set_language(self.0)
    }
}

#[test]
fn preferences_bilingual_tabs_reflow_native_edits_and_fit_measured_fonts() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let _restore = Restore(ui_text::current_language());
        for language in [DisplayLanguage::English, DisplayLanguage::SimplifiedChinese] {
            ui_text::set_language(language);
            let mut initial = draft();
            initial.general.language = language;
            let (hwnd, mut host) =
                preferences_window::create_window(HWND::default(), Page::General, None, initial)
                    .unwrap();
            let _guard = crate::desktop::Window(hwnd);
            let mut affinity = u32::MAX;
            GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
            assert_eq!(
                affinity, WDA_NONE.0,
                "PreferencesWindow must remain capturable during screenshots"
            );
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            for requested in [96, 120, 144, 192] {
                let fitted = resize(hwnd, requested, WIN_W, WIN_H);
                assert_eq!(host.borrow().dpi, fitted);
                let mut client = RECT::default();
                GetClientRect(hwnd, &mut client).unwrap();
                use neuro_mini_ui::theme::Graphite;
                for (index, theme) in [(2, Graphite::Dark), (1, Graphite::Light)] {
                    for (i, page) in Page::TABS.into_iter().enumerate() {
                        host.borrow_mut()
                            .handle_hit(hwnd, Hit::Tab(i), RECT::default());
                        if page == Page::General {
                            let button = host.borrow().picker[index];
                            SendMessageW(button, BM_CLICK, None, None);
                        } else if page == Page::About {
                            // The draft can differ from the live labels until Apply.
                            host.borrow_mut().state.draft.general.language = match language {
                                DisplayLanguage::English => DisplayLanguage::SimplifiedChinese,
                                DisplayLanguage::SimplifiedChinese => DisplayLanguage::English,
                            };
                        }
                        let _ = UpdateWindow(hwnd);
                        assert_eq!(host.borrow().form.theme(), theme, "{page:?} @ {requested}");
                        crate::desktop::modal_bitmap_fixture::print_with_surface(
                            hwnd,
                            &format!("settings-{language:?}-{theme:?}-{page:?}-{requested}"),
                            theme.colors().background,
                        );
                        if page == Page::General {
                            results::check_general(hwnd, &mut host, client, language, requested);
                        } else if page == Page::About {
                            results::check_version_label(hwnd, &host, client);
                            host.borrow_mut().state.draft.general.language = language;
                        }
                        if matches!(
                            page,
                            Page::General | Page::Shortcuts | Page::Interactions | Page::Naming
                        ) {
                            results::check_scroll_limits(
                                hwnd, &mut host, client, language, theme, requested,
                            );
                        }
                        let layout = preferences_geometry::compute_layout(
                            &host.borrow().state,
                            client,
                            host.borrow().dpi,
                        );
                        let rc = layout.rect_of(Hit::Tab(i)).unwrap();
                        let mut right = None;
                        for child in host.borrow().picker {
                            assert_eq!(IsWindowVisible(child).as_bool(), page == Page::General);
                            if page == Page::General {
                                let mut bounds = RECT::default();
                                GetWindowRect(child, &mut bounds).unwrap();
                                if let Some(last) = right {
                                    assert_eq!(last, bounds.left);
                                }
                                right = Some(bounds.right);
                                assert_eq!(bounds.bottom - bounds.top, px(host.borrow().dpi, 30));
                            }
                        }
                        let dc = GetDC(Some(hwnd));
                        let label = ui_text::text(page.tab_label_key());
                        let width =
                            preferences_theme::measure_text(dc, host.borrow().fonts.bold, label);
                        let _ = ReleaseDC(Some(hwnd), dc);
                        assert!(
                            width > 0 && width <= rc.right - rc.left,
                            "{label} @ {requested}: {width} vs {rc:?}"
                        );
                        for ep in layout.edits.iter().filter(|e| e.visible) {
                            let edit = host.borrow().edits[ep.slot as usize];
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
                                    && [
                                        host.borrow().fonts.body.0 as isize,
                                        host.borrow().fonts.mono.0 as isize
                                    ]
                                    .contains(&font)
                            );
                        }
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

unsafe fn check_sheet_drafts() {
    use crate::desktop::{modal_bitmap_fixture::print_with_surface, pin_layer_tree_paint::gdi_rgb};
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
    let _restore = Restore(ui_text::current_language());
    ui_text::set_language(DisplayLanguage::SimplifiedChinese);
    // Deliberately collide with chrome literals to catch remapping document colors.
    let mut initial = draft();
    initial.watermark.rgb = preferences_theme::TEXT;
    initial.watermark.enabled = true;
    let tpl = &mut initial.general.beautify_presets.active_slot_mut().template;
    tpl.background = "custom".into();
    tpl.colors = [[0x11, 0x17, 0x20], [0xf7, 0xf8, 0xef]];
    let mut session = Session::open(
        HWND::default(),
        Page::General,
        None,
        initial.clone(),
        None,
        Arc::new(crate::app_settings_document::Document::default()),
        true,
    )
    .unwrap();
    for (index, mode) in [(1, "light"), (2, "dark"), (0, "system")] {
        let button = session.host.borrow().picker[index];
        SendMessageW(button, BM_CLICK, None, None);
        let colors = session.host.borrow().form.theme().colors();
        for (hit, name, w, h) in [
            (Hit::BeautifyConfig, "beautify", 580, 546),
            (Hit::WmConfig, "watermark", 620, 524),
        ] {
            session.host.borrow_mut().pending_popup = Some((hit, RECT::default()));
            assert!(matches!(session.poll(), Poll::Open));
            let child = match hit {
                Hit::BeautifyConfig => session.beautify.as_ref().unwrap().hwnd(),
                _ => session.watermark.as_ref().unwrap().hwnd(),
            };
            assert!(!IsWindowEnabled(session.hwnd).as_bool());
            let edit = GetWindow(child, GW_CHILD).unwrap();
            for requested in [96, 120, 144, 192, 384] {
                let dpi = resize(child, requested, w, h);
                // Different requests can fit to the same DPI; keep their renders distinct.
                let fitted_mode;
                let mode = if dpi == requested {
                    mode
                } else {
                    fitted_mode = format!("{mode}-requested-{requested}");
                    &fitted_mode
                };
                let dib = crate::software_dib::Bitmap::new(D2D_SIZE_U {
                    width: px(dpi, w) as u32,
                    height: px(dpi, h) as u32,
                })
                .unwrap();
                let dc = dib.dc();
                let target = WPARAM(dc.0 as usize);
                SendMessageW(child, WM_PRINTCLIENT, Some(target), None);
                GdiFlush().ok().unwrap();
                let surface = GetPixel(dc, px(dpi, 10), px(dpi, 10));
                let mut bounds = RECT::default();
                GetClientRect(child, &mut bounds).unwrap();
                let (sample, rgb) = if hit == Hit::BeautifyConfig {
                    use preferences_beautify_modal_layout::{MHit, MLayout};
                    let presets = &initial.general.beautify_presets;
                    let layout =
                        MLayout::compute(&presets.active_slot().template, presets, bounds, dpi);
                    results::check_beautify_labels(
                        child,
                        dc,
                        bounds,
                        dpi,
                        presets,
                        mode,
                        colors.background,
                    );
                    (
                        layout.rect_of(MHit::ColorA).unwrap(),
                        preferences_theme::CONTROL,
                    )
                } else {
                    use preferences_watermark_modal_layout::{WHit, WLayout};
                    let layout = WLayout::compute(0, &initial.watermark, bounds, dpi);
                    let fonts = preferences_theme::Fonts::create(dpi);
                    for (i, token) in preferences_watermark_modal_layout::VIS_CHIPS
                        .iter()
                        .enumerate()
                    {
                        let chip = layout.rect_of(WHit::VisChip(i)).unwrap();
                        let width = preferences_theme::measure_text(dc, fonts.mono_sm, token);
                        assert!(
                            width + px(dpi, 4) <= chip.right - chip.left,
                            "clipped {token} at {dpi}: {width} in {}",
                            chip.right - chip.left
                        );
                    }
                    (
                        layout.rect_of(WHit::VisColorCustom).unwrap(),
                        initial.watermark.rgb,
                    )
                };
                let center = GetPixel(
                    dc,
                    (sample.left + sample.right) / 2,
                    (sample.top + sample.bottom) / 2,
                );
                assert_eq!(center, gdi_rgb(rgb), "{name}-{mode}-{dpi} sample");
                SendMessageW(
                    child,
                    WM_CTLCOLOREDIT,
                    Some(target),
                    Some(LPARAM(edit.0 as isize)),
                );
                let actual = [surface, GetBkColor(dc), GetTextColor(dc)];
                let expected = [colors.background, colors.field, colors.text].map(gdi_rgb);
                let label = format!("{name}-{mode}-{dpi}");
                assert_eq!(actual, expected, "{label}: background, field, text");
                print_with_surface(child, &label, colors.background);
                if requested == 96 {
                    results::check_picker(
                        child,
                        sample,
                        session.host.borrow().form.theme(),
                        &label,
                    );
                }
                SendMessageW(child, WM_THEMECHANGED, None, None);
                assert_eq!(GetWindow(child, GW_CHILD).unwrap(), edit);
            }
            SendMessageW(child, WM_CLOSE, None, None);
            assert!(matches!(session.poll(), Poll::Open));
            assert!(IsWindowEnabled(session.hwnd).as_bool());
            assert!(!IsWindow(Some(child)).as_bool());
            assert_eq!(
                session.host.borrow().state.draft.watermark,
                initial.watermark
            );
            assert_eq!(
                session.host.borrow().state.draft.general.beautify_presets,
                initial.general.beautify_presets
            );
        }
    }
}

unsafe fn cycle(dpi: u32) {
    let (hwnd, host) =
        preferences_window::create_window(HWND::default(), Page::General, None, draft()).unwrap();
    let guard = crate::desktop::Window(hwnd);
    let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    let fitted = resize(hwnd, dpi, WIN_W, WIN_H);
    assert_eq!(host.borrow().dpi, fitted);
    assert!(GetWindow(hwnd, GW_OWNER).unwrap_or_default().0.is_null());
    let initial = host.borrow().state.draft.clone();
    let theme = initial.general.theme;
    for watermark in [false, true] {
        if watermark {
            let sheet =
                preferences_watermark_modal::Sheet::open(hwnd, &initial.watermark, theme).unwrap();
            let child = sheet.hwnd();
            assert!(!IsWindowEnabled(hwnd).as_bool());
            let fitted = resize(child, dpi, 620, 524);
            use preferences_watermark_modal_layout::{WHit, WLayout};
            let ptr = GetWindowLongPtrW(child, GWLP_USERDATA)
                as *mut preferences_watermark_modal::ModalHost;
            assert!(!ptr.is_null());
            assert_eq!((*ptr).dpi, fitted);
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
            let presets = &initial.general.beautify_presets;
            let sheet = preferences_beautify_modal::Sheet::open(hwnd, presets, theme).unwrap();
            let child = sheet.hwnd();
            assert!(!IsWindowEnabled(hwnd).as_bool());
            resize(child, dpi, 580, 546);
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
    let child = host.borrow().edits[0];
    for key in [VK_ESCAPE, VK_RETURN] {
        PostMessageW(
            Some(child),
            WM_MOUSEWHEEL,
            WPARAM((-120i16 as u16 as usize) << 16),
            LPARAM(0),
        )
        .unwrap();
        PostMessageW(Some(child), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0)).unwrap();
        assert!(preferences_selects::run(hwnd, &host, Hit::LangSelect, rc).is_none());
        assert_eq!(
            host.borrow().state.draft.general.language == DisplayLanguage::English,
            key == VK_RETURN
        );
        assert!(host.borrow().state.open_select.is_none() && host.borrow().menu.is_none());
    }
    PostMessageW(Some(child), WM_LBUTTONDOWN, WPARAM(0), LPARAM(3)).unwrap();
    let click = preferences_selects::run(hwnd, &host, Hit::LangSelect, rc).unwrap();
    assert_eq!(
        (click.hwnd, click.message, click.lParam.0),
        (child, WM_LBUTTONDOWN, 3)
    );
    assert!(SetWindowSubclass(hwnd, Some(drive), 1, 0).as_bool());
    for event in [WM_CANCELMODE, WM_CLOSE] {
        PostMessageW(Some(hwnd), DRIVE, WPARAM(event as usize), LPARAM(0)).unwrap();
        for key in [VK_DOWN, VK_RETURN] {
            PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0)).unwrap();
        }
        let _ = preferences_selects::run(hwnd, &host, Hit::LangSelect, rc);
        assert_eq!(host.borrow().state.done, event == WM_CLOSE);
        assert!(host.borrow().state.draft.general.language == DisplayLanguage::English);
        let mut pending = MSG::default();
        for key in [VK_DOWN, VK_RETURN] {
            assert!(
                PeekMessageW(&mut pending, Some(hwnd), WM_KEYDOWN, WM_KEYDOWN, PM_REMOVE).as_bool()
            );
            assert_eq!(pending.wParam.0, key.0 as usize);
        }
    }
    let _ = RemoveWindowSubclass(hwnd, Some(drive), 1);
    drop(guard);
    let retired = host.borrow();
    assert!(!retired.alive.load(std::sync::atomic::Ordering::Acquire));
    assert!(retired.edits.iter().all(|&e| !IsWindow(Some(e)).as_bool()));
    assert!(!IsWindow(Some(hwnd)).as_bool());
}

#[test]
fn preferences_modal_dropdown_reentrancy_dpi_and_hwnd_resources_stay_bounded() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        check_sheet_drafts();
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
