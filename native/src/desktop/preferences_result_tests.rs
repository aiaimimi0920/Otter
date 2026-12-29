//! Replay real hit routing and EDIT notifications up to the application commit boundary.
use super::*;
use crate::desktop::modal_bitmap_fixture::print_with_surface;
use preferences_layout::EditSlot;

#[path = "preferences_segment_window_tests.rs"]
mod segments;
#[path = "preferences_sheet_commit_tests.rs"]
mod sheets;

// A private desktop may have no foreground window, so sample the real popup
// before the normal foreground guard can cancel its nested loop.
thread_local! {
    static PICKER: std::cell::Cell<Option<(HWND, HWND, COLORREF, COLORREF)>> = const { std::cell::Cell::new(None) };
    static RENDER: std::cell::RefCell<Option<(RECT,Vec<u8>)>>= const {std::cell::RefCell::new(None)};
}
fn sample_picker(popup: HWND) {
    unsafe {
        let edit = GetFocus();
        RENDER.replace(
            std::panic::catch_unwind(|| crate::desktop::modal_bitmap_fixture::client_rgb(popup))
                .ok(),
        );
        let dc = CreateCompatibleDC(None);
        if IsChild(popup, edit).as_bool() && !dc.is_invalid() {
            SendMessageW(
                popup,
                WM_CTLCOLOREDIT,
                Some(WPARAM(dc.0 as usize)),
                Some(LPARAM(edit.0 as isize)),
            );
            PICKER.set(Some((
                popup,
                GetWindow(popup, GW_OWNER).unwrap_or_default(),
                GetBkColor(dc),
                GetTextColor(dc),
            )));
        }
        if !dc.is_invalid() {
            let _ = DeleteDC(dc);
        }
        let _ = PostMessageW(
            Some(popup),
            WM_KEYDOWN,
            WPARAM(VK_ESCAPE.0 as usize),
            LPARAM(0),
        );
    }
}

pub(super) unsafe fn check_picker(
    owner: HWND,
    sample: RECT,
    theme: neuro_mini_ui::theme::Graphite,
    label: &str,
) {
    use crate::desktop::{color_dialog::ON_OPEN, pin_layer_tree_paint::gdi_rgb};
    ON_OPEN.set(Some(sample_picker));
    let xy = ((sample.top + sample.bottom) / 2) << 16 | ((sample.left + sample.right) / 2);
    SendMessageW(owner, WM_LBUTTONDOWN, None, Some(LPARAM(xy as isize)));
    let (popup, parent, bg, ink) = PICKER.take().expect("swatch must open a focused picker");
    assert_eq!(parent, owner);
    assert!(!IsWindow(Some(popup)).as_bool());
    let c = theme.colors();
    assert_eq!(
        (bg, ink),
        (gdi_rgb(c.control), gdi_rgb(c.text)),
        "picker must follow the draft"
    );
    use neuro_mini_ui::theme::{Face, Interaction};
    let (rect, rgb) = RENDER.take().expect("picker render");
    let [_, r, g, b] = theme
        .style(Face::Primary, Interaction::Idle, false)
        .fill
        .to_be_bytes();
    assert!(
        rgb.chunks_exact(3).filter(|p| *p == [r, g, b]).count() > 300,
        "{label}: missing primary action"
    );
    if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
        crate::desktop::modal_bitmap_fixture::save(
            &dir,
            &format!("picker-{label}"),
            c.panel,
            rect,
            &rgb,
        );
    }
}

pub(super) unsafe fn check_beautify_labels(
    child: HWND,
    dc: HDC,
    bounds: RECT,
    dpi: u32,
    presets: &crate::app_settings_document::BeautifyPresets,
    mode: &str,
    surface: u32,
) {
    use preferences_beautify_modal_layout::{MLayout, GEOMETRY_LABEL_DIP};
    use preferences_theme::{measure_text, Fonts};
    let _restore = Restore(ui_text::current_language());
    ui_text::set_language(DisplayLanguage::English);
    let layout = MLayout::compute(&presets.active_slot().template, presets, bounds, dpi);
    let fonts = Fonts::create(dpi);
    let title = layout.title_pill;
    assert!(
        measure_text(
            dc,
            fonts.bold,
            ui_text::text("preferences-beautify-modal-title")
        ) + px(dpi, 12)
            <= title.right - title.left,
        "clipped English title at {dpi}"
    );
    let label = px(dpi, GEOMETRY_LABEL_DIP);
    assert!(
        measure_text(
            dc,
            fonts.body,
            ui_text::text("preferences-beautify-geometry")
        ) <= label,
        "clipped geometry label at {dpi}"
    );
    assert!(layout.sheet.left + px(dpi, 18) + label + px(dpi, 54) <= layout.edit_boxes[0].1.left);
    print_with_surface(child, &format!("beautify-en-{mode}-{dpi}"), surface);
}

// ON_OPEN receives the fitted DPI; different requests can fit to the same value.
thread_local! {
    static MENU_REQUEST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(super) unsafe fn check_general(
    hwnd: HWND,
    host: &preferences_window::Host,
    client: RECT,
    language: DisplayLanguage,
    requested: u32,
) {
    use super::preferences_dropdown::ON_OPEN;
    let dpi = host.borrow().dpi;
    let layout = preferences_geometry::compute_layout(&host.borrow().state, client, dpi);
    let anchor = layout.rect_of(Hit::LangSelect).unwrap();
    MENU_REQUEST.set(requested);
    ON_OPEN.set(Some(sample_dropdown));
    PostMessageW(
        Some(hwnd),
        WM_KEYDOWN,
        WPARAM(VK_ESCAPE.0 as usize),
        LPARAM(0),
    )
    .unwrap();
    assert!(preferences_selects::run(hwnd, host, Hit::LangSelect, anchor).is_none());
    assert!(ON_OPEN.take().is_none());
    assert_eq!(host.borrow().state.draft.general.language, language);
}

// Drive the real WM_TIMER branch without sleeping or moving the user's cursor.
unsafe fn wheel_to(hwnd: HWND, host: &preferences_window::Host, delta: i16, target: i32) {
    let start = host.borrow().state.scroll;
    SendMessageW(
        hwnd,
        WM_MOUSEWHEEL,
        Some(WPARAM((delta as u16 as usize) << 16)),
        None,
    );
    let mut remaining = host.borrow().state.scroll.abs_diff(target);
    if start != target {
        assert!(
            remaining > 0 && remaining < start.abs_diff(target),
            "expected an intermediate frame"
        );
    }
    for _ in 0..32 {
        if remaining == 0 {
            break;
        }
        SendMessageW(
            hwnd,
            WM_TIMER,
            Some(WPARAM(preferences_scroll::TIMER)),
            None,
        );
        let next = host.borrow().state.scroll.abs_diff(target);
        assert!(
            next < remaining,
            "scroll stalled on {:?}",
            host.borrow().state.page
        );
        remaining = next;
    }
    assert_eq!(
        host.borrow().state.scroll,
        target,
        "{:?} @ {}",
        host.borrow().state.page,
        host.borrow().dpi
    );
}

pub(super) unsafe fn check_scroll_limits(
    hwnd: HWND,
    host: &preferences_window::Host,
    client: RECT,
    language: DisplayLanguage,
    theme: neuro_mini_ui::theme::Graphite,
    requested: u32,
) {
    let dpi = host.borrow().dpi;
    let page = host.borrow().state.page;
    let first = preferences_geometry::compute_layout(&host.borrow().state, client, dpi);
    let max = first.scroll_thumb.map_or(0, |(_, _, max)| max);
    assert_eq!(max == 0, page == Page::General);
    assert_eq!(host.borrow().state.scroll, 0);
    for (delta, target) in [(i16::MIN, max), (i16::MAX, 0)] {
        wheel_to(hwnd, host, delta, target);
        let layout = preferences_geometry::compute_layout(&host.borrow().state, client, dpi);
        for ep in layout.edits {
            assert_eq!(
                IsWindowVisible(host.borrow().edits[ep.slot as usize]).as_bool(),
                ep.visible,
                "{:?} at {target}",
                ep.slot
            );
        }
        if target > 0 {
            print_with_surface(
                hwnd,
                &format!("settings-bottom-{page:?}-{language:?}-{theme:?}-{requested}"),
                theme.colors().background,
            );
        }
    }
}

fn sample_dropdown(hwnd: HWND, dpi: u32, theme: neuro_mini_ui::theme::Graphite) {
    let language = ui_text::current_language();
    let requested = MENU_REQUEST.take();
    unsafe {
        print_with_surface(
            hwnd,
            &format!("menu-{language:?}-{theme:?}-{requested}"),
            theme.colors().panel,
        );
        let (bounds, rgb) = crate::desktop::modal_bitmap_fixture::client_rgb(hwnd);
        let x = bounds.right - px(dpi, 19);
        let y = px(dpi, 5)
            + px(dpi, 30) * i32::from(language == DisplayLanguage::English)
            + px(dpi, 30) / 2;
        let [_, r, g, b] = theme.colors().accent.to_be_bytes();
        let mut closest = u16::MAX;
        for row in y - px(dpi, 6)..=y + px(dpi, 6) {
            for col in x - px(dpi, 6)..=x + px(dpi, 6) {
                let i = ((row * bounds.right + col) * 3) as usize;
                let distance = u16::from(rgb[i].abs_diff(r))
                    + u16::from(rgb[i + 1].abs_diff(g))
                    + u16::from(rgb[i + 2].abs_diff(b));
                closest = closest.min(distance);
            }
        }
        assert!(
            closest < 60,
            "selected checkmark {theme:?} @ {dpi}: RGB distance {closest}"
        );
    }
}

pub(super) unsafe fn check_version_label(
    hwnd: HWND,
    host: &preferences_window::Host,
    client: RECT,
) {
    let dpi = host.borrow().dpi;
    let layout = preferences_geometry::compute_layout(&host.borrow().state, client, dpi);
    let left = layout.sheet.left + px(dpi, 18);
    let xs = preferences_paint_tabs::about_version_xs(layout.rows[0], left, dpi);
    let dc = GetDC(Some(hwnd));
    let width = preferences_theme::measure_text(
        dc,
        host.borrow().fonts.body,
        ui_text::text("preferences-about-version"),
    );
    let _ = ReleaseDC(Some(hwnd), dc);
    assert!(
        width + px(dpi, 4) <= xs.ver_x - left,
        "version label @ {dpi}: {width}"
    );
}

unsafe fn point_for(session: &Session, hit: Hit) -> LPARAM {
    let hwnd = session.hwnd;
    let mut client = RECT::default();
    GetClientRect(hwnd, &mut client).unwrap();
    let host = session.host.borrow();
    let layout = preferences_geometry::compute_layout(&host.state, client, host.dpi);
    let r = layout.rect_of(hit).unwrap();
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    assert_eq!(layout.hit_test(x, y), Some(hit));
    LPARAM(((y << 16) | x) as isize)
}

unsafe fn click(hwnd: HWND, point: LPARAM) {
    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(point));
    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(point));
}

unsafe fn replay(action: &str) {
    use neuro_mini_ui::theme::{Graphite, Preference};
    let mut initial = draft();
    initial.general.autostart = Some(false);
    let source = Arc::new(crate::app_settings_document::Document::default());
    let mut session = Session::open(
        HWND::default(),
        Page::General,
        None,
        initial.clone(),
        None,
        source.clone(),
        true,
    )
    .unwrap();
    let hwnd = session.hwnd;
    assert_eq!(GetFocus(), hwnd);
    if action == "apply" {
        print_with_surface(hwnd, "preferences-general", preferences_theme::SURFACE);
    } else if action == "enter" {
        print_with_surface(hwnd, "preferences-zh-dark", preferences_theme::SURFACE);
    }
    for (index, mode) in [
        (0, Preference::System),
        (2, Preference::Dark),
        (1, Preference::Light),
    ] {
        let button = session.host.borrow().picker[index];
        assert!(IsWindowVisible(button).as_bool());
        SendMessageW(button, BM_CLICK, None, None);
        assert_eq!(session.host.borrow().state.draft.general.theme, mode);
        assert_eq!(session.host.borrow().form.theme(), graphite::resolve(mode));
        if mode == Preference::System {
            let system = graphite::resolve(mode);
            session.host.borrow_mut().refresh_theme(
                hwnd,
                if system == Graphite::Dark {
                    Graphite::Light
                } else {
                    Graphite::Dark
                },
            );
            SendMessageW(hwnd, WM_THEMECHANGED, None, None);
            assert_eq!(session.host.borrow().form.theme(), system);
            assert_eq!(
                session.host.borrow().state.draft.general.theme,
                Preference::System
            );
        }
        let picker = session.host.borrow().picker;
        for (i, child) in picker.iter().enumerate() {
            assert_eq!(
                SendMessageW(*child, BM_GETCHECK, None, None).0,
                isize::from(i == index)
            );
        }
    }
    let light = Graphite::Light.colors().background;
    // Keyboard navigation uses the native radio group, not a second command dispatcher.
    let radio = session.host.borrow().picker[1];
    let _ = SetFocus(Some(radio));
    for (key, index, mode) in [
        (VK_RIGHT, 2, Preference::Dark),
        (VK_LEFT, 1, Preference::Light),
    ] {
        assert!(session.translate(&MSG {
            hwnd: GetFocus(),
            message: WM_KEYDOWN,
            wParam: WPARAM(key.0 as usize),
            lParam: LPARAM(1),
            ..Default::default()
        }));
        assert_eq!(GetFocus(), session.host.borrow().picker[index]);
        assert_eq!(session.host.borrow().state.draft.general.theme, mode);
    }
    if action == "apply" {
        print_with_surface(hwnd, "preferences-light", light);
    } else if action == "enter" {
        print_with_surface(hwnd, "preferences-zh-light", light);
    }
    // The live EDIT values are authoritative at Apply, not their creation-time notifications.
    assert_eq!(
        session.host.borrow().read_edit(EditSlot::VaultTemplate),
        initial.runtime_prefs.vault_export.template
    );
    let mut expected = session.host.borrow().state.draft.clone();
    assert_eq!(
        expected.runtime_prefs.close_to_tray,
        initial.runtime_prefs.close_to_tray
    );
    assert_eq!(
        expected.runtime_prefs.vault_export.template,
        initial.runtime_prefs.vault_export.template
    );
    click(hwnd, point_for(&session, Hit::CloseToTrayToggle));
    expected.runtime_prefs.close_to_tray = !initial.runtime_prefs.close_to_tray;
    assert!(session.host.borrow().state.draft == expected);
    assert!(matches!(session.poll(), Poll::Open));
    click(hwnd, point_for(&session, Hit::Tab(3)));
    assert_eq!(session.host.borrow().state.page, Page::Naming);
    let edit = GetDlgItem(Some(hwnd), 500).unwrap();
    assert!(IsWindowVisible(edit).as_bool());
    let _ = SetFocus(Some(edit));
    assert_eq!(GetFocus(), edit);
    assert_eq!(
        session.host.borrow().state.focused_edit,
        Some(EditSlot::NameSave)
    );
    let pattern = "湖畔_{date}";
    SetWindowTextW(edit, &windows::core::HSTRING::from(pattern)).unwrap();
    use windows::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};
    SendMessageW(edit, EM_SETSEL, Some(WPARAM(1)), Some(LPARAM(3)));
    // A stale surface after a Windows broadcast must refresh without recreating the EDIT.
    session
        .host
        .borrow_mut()
        .refresh_theme(hwnd, Graphite::Dark);
    SendMessageW(hwnd, WM_SETTINGCHANGE, None, None);
    assert_eq!(session.host.borrow().form.theme(), Graphite::Light);
    assert_eq!(GetFocus(), edit);
    assert_eq!(SendMessageW(edit, EM_GETSEL, None, None).0, 1 | (3 << 16));
    assert_eq!(session.host.borrow().read_edit(EditSlot::NameSave), pattern);
    expected.naming.sticker_save_pattern = pattern.into();
    assert!(session.host.borrow().state.draft == expected);
    click(hwnd, point_for(&session, Hit::Tab(0)));
    assert!(!IsWindowVisible(edit).as_bool());
    click(hwnd, point_for(&session, Hit::Tab(3)));
    assert_eq!(GetDlgItem(Some(hwnd), 500).unwrap(), edit);
    assert_eq!(session.host.borrow().read_edit(EditSlot::NameSave), pattern);
    let _ = SetFocus(Some(edit));
    assert_eq!(GetFocus(), edit);
    match action {
        "apply" => {
            print_with_surface(hwnd, "preferences-naming", light);
            // Invalid input must leave the draft available for correction.
            let length = GetDlgItem(Some(hwnd), 503).unwrap();
            SetWindowTextW(length, windows::core::w!("")).unwrap();
            click(hwnd, point_for(&session, Hit::Apply));
            assert!(matches!(session.poll(), Poll::Open));
            assert!(
                session.host.borrow().state.status_is_error
                    && session.host.borrow().state.result.is_none()
            );
            assert_eq!(session.host.borrow().read_edit(EditSlot::NameSave), pattern);
            print_with_surface(hwnd, "preferences-error", light);
            SetWindowTextW(
                length,
                &windows::core::HSTRING::from(initial.naming.title_max_length.to_string()),
            )
            .unwrap();
            click(hwnd, point_for(&session, Hit::Apply));
        }
        "cancel" => click(hwnd, point_for(&session, Hit::Cancel)),
        "close" => click(hwnd, point_for(&session, Hit::Close)),
        "enter" | "escape" => {
            let key = if action == "enter" {
                VK_RETURN
            } else {
                VK_ESCAPE
            };
            assert!(session.translate(&MSG {
                hwnd: GetFocus(),
                message: WM_KEYDOWN,
                wParam: WPARAM(key.0 as usize),
                lParam: LPARAM(1),
                ..Default::default()
            }));
        }
        _ => unreachable!(),
    }
    let submitted = matches!(action, "apply" | "enter");
    match session.poll() {
        Poll::Applied {
            before,
            next,
            source: returned,
            startup,
        } if submitted => {
            assert!(*before == initial, "{action}: initial snapshot changed");
            let mut committed = initial.clone();
            committed.general.theme = Preference::Light;
            committed.runtime_prefs.close_to_tray = !initial.runtime_prefs.close_to_tray;
            committed.naming.sticker_save_pattern = pattern.into();
            assert!(*next == committed, "{action}: unexpected draft delta");
            assert!(Arc::ptr_eq(&source, &returned) && startup.is_none());
        }
        Poll::Cancelled if !submitted => {}
        _ => panic!("{action}: wrong result"),
    }
    // A second poll cannot replay the write.
    assert!(matches!(session.poll(), Poll::Cancelled));
    drop(session);
    assert!(!IsWindow(Some(hwnd)).as_bool() && !IsWindow(Some(edit)).as_bool());
}

#[path = "preferences_foreground_tests.rs"]
mod foreground;

#[test]
fn preferences_draft_focus_and_single_result_survive_tab_changes() {
    // One desktop per test; each action still opens and drops its own session.
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        use crate::display_language::DisplayLanguage;
        let _restore = Restore(crate::ui_text::current_language());
        for action in ["apply", "cancel", "close", "enter", "escape"] {
            crate::ui_text::set_language(if action == "enter" {
                DisplayLanguage::SimplifiedChinese
            } else {
                DisplayLanguage::English
            });
            replay(action);
        }
    });
    if std::env::var("OTTER_TEST_FOREGROUND_DRAFT").as_deref() == Ok("interactive") {
        unsafe { foreground::run() };
    }
}
