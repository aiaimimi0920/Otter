//! Drive the real export panel and its shared, modeless watermark sheet on a private desktop.
//! Verifies profile-scoped chrome, capture exclusion, visible outline contrast and blind watermark extraction.
use super::*;
use crate::desktop::{image::Image, preferences_dialog::watermark_sheet_window_tests as sheet};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{System::Threading::GetCurrentThreadId, UI::Input::KeyboardAndMouse::IsWindowEnabled},
};

unsafe fn owned(owner: HWND) -> HWND {
    unsafe extern "system" fn find(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        let (owner, out) = &mut *(lp.0 as *mut (HWND, HWND));
        if GetWindow(h, GW_OWNER).is_ok_and(|w| w == *owner) && IsWindowVisible(h).as_bool() {
            *out = h;
            return false.into();
        }
        true.into()
    }
    let mut state = (owner, HWND::default());
    let _ = EnumThreadWindows(
        GetCurrentThreadId(),
        Some(find),
        LPARAM(&mut state as *mut _ as isize),
    );
    assert!(!state.1.is_invalid(), "missing owned window for {owner:?}");
    state.1
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Open,
    Lens,
    Restore,
    Done,
}

struct Drive {
    pass: usize,
    root: PathBuf,
    sheet: HWND,
    step: Step,
    since: Instant,
    panic: Option<Box<dyn std::any::Any + Send>>,
}

thread_local! { static DRIVER: Cell<Option<Drive>> = const { Cell::new(None) }; }

// Dispatch from the fixture owner's timer. Between steps the normal pump delivers the
// preview and publication timers. No cross-thread pointer reads or nested dialog loop.
unsafe extern "system" fn tick(owner: HWND, _: u32, _: usize, _: u32) {
    let Some(mut d) = DRIVER.take() else { return };
    if let Err(panic) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| d.advance(owner)))
    {
        d.panic = Some(panic);
        // Never unwind through a Win32 callback. The fixture runs on a disposable thread.
        PostQuitMessage(1);
    }
    DRIVER.set(Some(d));
}

impl Drive {
    unsafe fn advance(&mut self, owner: HWND) {
        assert!(
            self.since.elapsed() < Duration::from_secs(8),
            "watermark pass {} stalled at {:?}",
            self.pass,
            self.step
        );
        let dialog = owned(owner);
        assert!(GetDlgItem(Some(dialog), layout::WM_CONFIG_BTN).is_ok());
        let panel = GetWindowLongPtrW(dialog, USER) as *mut Panel;
        assert!(!panel.is_null());
        match self.step {
            Step::Open => {
                assert!(IsWindowEnabled(dialog).as_bool());
                (*panel).watermark_editor.root = Some(self.root.clone());
                SendDlgItemMessageW(
                    dialog,
                    layout::WM_CONFIG_BTN,
                    BM_CLICK,
                    WPARAM(0),
                    LPARAM(0),
                );
                self.sheet = owned(dialog);
                assert!(!IsWindowEnabled(dialog).as_bool());
                assert!(IsWindowEnabled(self.sheet).as_bool());
                if self.pass < 2 {
                    print_owned_modal(
                        dialog,
                        if self.pass == 0 {
                            "export"
                        } else {
                            "zh-export"
                        },
                    );
                }
                check_export_chrome(dialog, self.pass);
                sheet::configure(self.sheet, self.pass);
                self.step = if self.pass == 0 {
                    Step::Lens
                } else {
                    Step::Restore
                };
            }
            Step::Lens => {
                if !sheet::finish_lens(self.sheet) {
                    return;
                }
                self.step = Step::Restore;
            }
            Step::Restore => {
                if IsWindow(Some(self.sheet)).as_bool() {
                    return;
                }
                assert!(IsWindowEnabled(dialog).as_bool());
                assert!(!(*panel).watermark_editor.is_open());
                let mark = &(*panel).mark;
                let pattern = [
                    "{sourceApp}",
                    "Otter",
                    "CANCELLED DRAFT",
                    "EXPLICIT DEFAULT",
                ][self.pass];
                assert_eq!(mark.pattern, pattern);
                assert_eq!(mark.enabled, self.pass != 2);
                assert_eq!(mark.invisible.enabled, self.pass == 0);
                self.step = Step::Done;
                let command = if self.pass == 0 { IDOK } else { IDCANCEL };
                SendMessageW(dialog, WM_COMMAND, Some(WPARAM(command.0 as usize)), None);
            }
            Step::Done => panic!("export did not close"),
        }
        self.since = Instant::now();
    }
}

unsafe fn check_export_chrome(window: HWND, pass: usize) {
    assert!(!read_field(window, 350).is_empty(), "custom title");
    assert_ne!(
        GetWindowLongW(window, GWL_STYLE) as u32 & WS_CAPTION.0,
        WS_CAPTION.0
    );
    let mut affinity = WINDOW_DISPLAY_AFFINITY::default();
    GetWindowDisplayAffinity(window, &mut affinity.0).unwrap();
    assert_eq!(affinity, WDA_NONE);

    use windows::Win32::Graphics::Gdi::*;
    let prop = w!("Otter.Export.Light");
    let previous = RemovePropW(window, prop).ok();
    let btn = GetDlgItem(Some(window), 2).unwrap();
    let mut rect = RECT::default();
    GetClientRect(btn, &mut rect).unwrap();
    let bitmap =
        crate::software_dib::Bitmap::new(windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
            width: rect.right as u32,
            height: rect.bottom as u32,
        })
        .unwrap();
    let dc = bitmap.dc();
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
    use neuro_mini_ui::theme::{Density, Graphite, Metrics};
    let theme = if pass == 1 {
        Graphite::Light
    } else {
        Graphite::Dark
    };
    let m = Metrics::new(
        windows::Win32::UI::HiDpi::GetDpiForWindow(btn),
        Density::Normal,
    );
    let (face, ring) = (
        (m.focus_margin + 3 * m.border, rect.bottom / 2),
        (rect.right / 2, m.focus_margin - 1),
    );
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
    assert_eq!(unfocused, color(colors.panel));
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
    assert_eq!(light, dark, "the export page ignores obsolete light flags");
    assert_eq!(light_list, dark_list);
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
        let scratch = sheet::Scratch::new();
        let root = scratch.0.clone();
        let owner = crate::desktop::Window(
            CreateWindowExW(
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
            .unwrap(),
        );
        let policy = root.join("static-export-policy.json");
        for pass in 0..4 {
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
            if pass == 1 {
                crate::ui_text::set_language(crate::ui_text::DisplayLanguage::SimplifiedChinese);
            }
            let pref = preference::Preference::load(Some(&root)).unwrap();
            assert_eq!(pref.mark.pattern, "Otter");
            assert_eq!(pref.mark.enabled, pass != 0);
            DRIVER.set(Some(Drive {
                pass,
                root: root.clone(),
                sheet: HWND::default(),
                step: Step::Open,
                since: Instant::now(),
                panic: None,
            }));
            let timer = SetTimer(Some(owner.0), 0x5754, 20, Some(tick));
            assert_ne!(timer, 0);
            let calls = std::cell::Cell::new(0);
            let picked = choose_remembered(
                owner.0,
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
            KillTimer(Some(owner.0), timer).unwrap();
            let driver = DRIVER.take().unwrap();
            if let Some(panic) = driver.panic {
                std::panic::resume_unwind(panic);
            }
            let picked = picked.unwrap();
            assert_eq!(driver.step, Step::Done);
            assert!(IsWindowEnabled(owner.0).as_bool());
            assert!(!IsWindow(Some(driver.sheet)).as_bool());
            assert_eq!(calls.get(), usize::from(pass == 0));
            if pass != 0 {
                assert!(picked.is_none());
                if pass < 3 {
                    assert_eq!(std::fs::read(&policy).unwrap(), br#"{"watermark":true}"#);
                }
                continue;
            }
            let choice = picked.unwrap();
            assert_eq!(choice.path.parent(), Some(root.as_path()));
            let path = choice.path.clone();
            let flattened = choice
                .draft
                .flatten_png(&std::sync::atomic::AtomicBool::new(false))
                .unwrap();
            choice.commit().unwrap();
            let image = crate::desktop::export::decode_png(std::fs::read(&path).unwrap());
            assert_eq!(
                (flattened.width, flattened.height),
                (image.width, image.height)
            );
            assert!(
                flattened.pixels[..] == image.pixels[..],
                "paginated pixels must include both watermarks exactly once"
            );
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

            assert!(!policy.exists());
            std::fs::write(&policy, br#"{"watermark":true}"#).unwrap();
        }
        let saved = preference::Preference::load(Some(&root)).unwrap().mark;
        assert_eq!(saved.pattern, "EXPLICIT DEFAULT");
        assert!(saved.enabled && !saved.invisible.enabled);
    });
}
