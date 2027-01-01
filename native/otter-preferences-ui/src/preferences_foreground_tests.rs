//! Opt-in real desktop pass: language draft + About + Cancel, then reopen,
//! switch to Light, scroll, apply watermark #336699 and apply the draft.
//! Do not start the resident, register shortcuts or write the application profile.
use super::*;
use neuro_mini_ui::theme::Preference;
pub(super) unsafe fn run() {
    use windows::Win32::UI::HiDpi::*;
    struct Reset(DPI_AWARENESS_CONTEXT);
    impl Drop for Reset {
        fn drop(&mut self) {
            unsafe {
                let _ = SetThreadDpiAwarenessContext(self.0);
            }
        }
    }
    let _dpi = Reset(SetThreadDpiAwarenessContext(
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    ));
    assert!(!_dpi.0.is_invalid());
    let _apt = otter_desktop_kit::host_apartment::Apartment::new().unwrap();
    let _restore = Restore(ui_text::current_language());
    ui_text::set_language(DisplayLanguage::English);
    let mut initial = draft();
    initial.general.language = DisplayLanguage::English;
    initial.general.theme = Preference::Dark;
    initial.watermark.enabled = true;
    initial.watermark.rgb = 0x234567;
    run_window(initial.clone(), true);
    run_window(initial, false);
}
unsafe fn run_window(initial: Draft, cancel: bool) {
    let mut about_in_draft = false;
    let mut session = Session::open(
        HWND::default(),
        Page::General,
        None,
        initial,
        None,
        Arc::new(crate::app_settings_document::Document::default()),
        true,
    )
    .unwrap();
    let hwnd = session.hwnd;
    let timeout = SetTimer(Some(hwnd), 0x7284, 600_000, None);
    assert_ne!(timeout, 0);
    let mut last = None;
    let mut clicks = 0;
    let mut wheels = 0;
    let mut msg = MSG::default();
    println!(
        "foreground PID={} dpi={}",
        std::process::id(),
        session.host.borrow().dpi
    );
    loop {
        assert!(GetMessageW(&mut msg, None, 0, 0).0 > 0);
        assert!(
            !(msg.hwnd == hwnd && msg.message == WM_TIMER && msg.wParam.0 == timeout),
            "foreground run timed out"
        );
        if msg.message == WM_LBUTTONDOWN {
            clicks += 1;
        }
        if msg.message == WM_MOUSEWHEEL {
            wheels += 1;
        }
        if !session.translate(&msg) {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let result = session.poll();
        let draft = &session.host.borrow().state.draft;
        let state = (
            draft.general.theme,
            session.watermark.is_some(),
            session.beautify.is_some(),
            draft.watermark.rgb,
            GetForegroundWindow() == hwnd,
            draft.general.language == DisplayLanguage::English,
            session.host.borrow().state.page == Page::About,
        );
        about_in_draft |= !state.5 && state.6;
        if last != Some(state) {
            println!(
                "theme={:?} watermark={} beautify={} rgb={:06x} main_foreground={} english={} about={}",
                state.0, state.1, state.2, state.3, state.4,state.5,state.6
            );
            last = Some(state);
        }
        match result {
            Poll::Open => continue,
            Poll::Cancelled => {
                assert!(cancel && about_in_draft);
                println!("cancelled after pending language change on About");
                break;
            }
            Poll::Applied { before, next, .. } => {
                println!(
                    "clicks={clicks} wheels={wheels} applied={:?} rgb={:06x}",
                    next.general.theme, next.watermark.rgb
                );
                assert!(!cancel && clicks > 0 && wheels > 0);
                assert!(
                    before.general.language == DisplayLanguage::English
                        && next.general.language == DisplayLanguage::English
                );
                assert_eq!(before.general.theme, Preference::Dark);
                assert_eq!(next.general.theme, Preference::Light);
                assert_eq!(before.watermark.rgb, 0x234567);
                assert_eq!(next.watermark.rgb, 0x336699);
                break;
            }
        }
    }
    drop(session);
    assert!(!IsWindow(Some(hwnd)).as_bool());
}
