//! Pure anchor and action models plus HWND provenance, keyboard, and countdown regressions.
use super::*;
use crate::desktop::Window;
use otter_core::record_webcam_pip::{PipShape, PipSize};

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

fn fixture() -> Hud {
    Hud {
        hint: Default::default(),
        window: None,
        rect: rect(250, 360, 890, 840),
        work: rect(0, 0, 1920, 1080),
        launch: Box::new(|_, _, _| Err(io::Error::other("unexpected launch"))),
        flags: Default::default(),
        fps: Cell::new(30),
        last_status: Default::default(),
        closing: Default::default(),
        job: Default::default(),
        output: Default::default(),
        ui: Default::default(),
    }
}

unsafe fn dialog(s: &Hud) -> Window {
    Window(
        CreateDialogIndirectParamW(
            None,
            template().as_ptr().cast(),
            None,
            Some(super::super::proc),
            LPARAM(s as *const _ as isize),
        )
        .unwrap(),
    )
}

unsafe fn click(owner: HWND, id: i32) {
    let ctl = GetDlgItem(Some(owner), id).unwrap();
    SendMessageW(
        owner,
        WM_COMMAND,
        Some(WPARAM(id as usize)),
        Some(LPARAM(ctl.0 as isize)),
    );
}

unsafe fn bounds(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    GetWindowRect(hwnd, &mut r).unwrap();
    r
}

#[test]
fn all_four_flyouts_follow_trigger_edges_and_clamp_on_signed_work_areas() {
    let work = rect(-2400, -1500, 0, 0);
    let trigger = rect(-1200, -800, -1160, -760);
    for dpi in [96, 120, 144, 192] {
        let px = |n: i32| (n * dpi + 48) / 96;
        for (id, panel, width) in [
            (22, Panel::Dimensions, 224),
            (31, Panel::Output, 268),
            (39, Panel::Webcam, 286),
            (41, Panel::More, 276),
        ] {
            assert_eq!(Panel::for_trigger(id), Some(panel));
            let down = panel.bounds(trigger, work, false, dpi as u32);
            let up = panel.bounds(trigger, work, true, dpi as u32);
            assert_eq!(down.top, trigger.bottom + px(6), "{panel:?}");
            assert_eq!(up.bottom, trigger.top - px(6), "{panel:?}");
            assert_eq!((up.left, up.right), (down.left, down.right));
            assert_eq!(down.right - down.left, px(width));
            match panel {
                Panel::Dimensions | Panel::Output => assert_eq!(down.left, trigger.left),
                Panel::Webcam => {
                    assert!((down.left + down.right - trigger.left - trigger.right).abs() <= 1)
                }
                Panel::More => assert_eq!(down.right, trigger.right),
            }
            for edge in [rect(-2400, -1500, -2370, -1460), rect(-30, -40, 0, 0)] {
                let panel = panel.bounds(edge, work, edge.top > -100, dpi as u32);
                assert!(work.left <= panel.left && panel.right <= work.right);
                assert!(work.top <= panel.top && panel.bottom <= work.bottom);
            }
        }
    }
}

#[test]
fn popup_rows_keep_each_action_hittable_and_reject_undersized_direct_capture() {
    use Action::*;
    let s = fixture();
    let p = &s.ui.popup;
    let hw = HWND::default();
    for (panel, actions) in [
        (
            Panel::Dimensions,
            vec![
                Preset(FramePreset::Free),
                Preset(FramePreset::FullHd1080),
                Preset(FramePreset::Hd720),
                Preset(FramePreset::Ratio16x9),
                Preset(FramePreset::Ratio1x1),
            ],
        ),
        (
            Panel::Output,
            vec![
                Command(27),
                Command(28),
                Command(24),
                Command(25),
                Command(26),
            ],
        ),
        (
            Panel::More,
            vec![Command(40), Command(29), Command(42), Command(23)],
        ),
        (
            Panel::Webcam,
            vec![
                Webcam(Camera::Toggle),
                Webcam(Camera::Shape(PipShape::Circle)),
                Webcam(Camera::Shape(PipShape::Squircle)),
                Webcam(Camera::Size(PipSize::Small)),
                Webcam(Camera::Size(PipSize::Medium)),
                Webcam(Camera::Size(PipSize::Large)),
                Webcam(Camera::Mirror),
                Webcam(Camera::List),
            ],
        ),
    ] {
        p.model.replace(rows::build(hw, &s, panel));
        let model = p.model.borrow();
        assert_eq!(model.len(), actions.len());
        for (item, expected) in model.iter().zip(actions) {
            let r = item.rc;
            let xy = ((r.left + r.right) / 2) | (((r.top + r.bottom) / 2) << 16);
            assert_eq!(p.hit(LPARAM(xy as isize)), Some(expected), "{panel:?}");
            assert!(!item.text.is_empty());
        }
        assert_eq!(p.hit(LPARAM(0)), None);
    }
    s.ui.live_rect.set(Some(rect(10, 10, 42, 42)));
    let output = rows::build(hw, &s, Panel::Output);
    assert!(!output[1].enabled);
    assert!(output[0].selected && output[3].selected);
}

#[test]
fn hidden_hud_routes_protected_flyouts_and_mutually_exclusive_settings() {
    unsafe {
        use windows::Win32::UI::Controls::{TTM_GETTIPBKCOLOR, TTM_GETTIPTEXTCOLOR};
        let s = fixture();
        let window = dialog(&s);
        let h = window.0;
        let p = &s.ui.popup;
        let original = bounds(h);
        let tip = s.ui.theme.tooltip();
        hints::protected(tip).unwrap();
        let c = appearance::current().colors();
        for (msg, color) in [(TTM_GETTIPBKCOLOR, c.panel), (TTM_GETTIPTEXTCOLOR, c.text)] {
            assert_eq!(
                SendMessageW(tip, msg, None, None).0 as u32,
                modal_shell::bgr(color).0
            );
        }
        // A valid ID cannot be paired with an unrelated HWND.
        SendMessageW(h, WM_COMMAND, Some(WPARAM(31)), Some(LPARAM(h.0 as isize)));
        assert!(!p.is_open());
        for id in [22, 31, 39, 41] {
            click(h, id);
            let popup = p.hwnd();
            let panel = Panel::for_trigger(id).unwrap();
            assert_eq!(p.panel.get(), Some(panel));
            hints::protected(popup).unwrap();
            assert_eq!(bounds(popup), panel.anchor(h, &s).unwrap());
            let (_, rgb) = crate::desktop::modal_bitmap_fixture::client_rgb(popup);
            assert_eq!(&rgb[..3], &c.edge.to_be_bytes()[1..], "{panel:?} outline");
            assert!(rgb
                .chunks_exact(3)
                .any(|px| px == &c.panel.to_be_bytes()[1..]));
            assert_eq!(bounds(h), original);
            assert!(!s.flags.webcam_frame.is_active());
            assert!(s.ui.webcam_session.borrow().is_none());
            click(h, id);
            assert!(!p.is_open() && !IsWindow(Some(popup)).as_bool());
        }
        // A style edit is not camera authorization; no hardware is required.
        s.ui.interactive.set(true);
        click(h, ID_WEBCAM_PIP);
        let mirror = s.flags.pip_style.lock().unwrap().mirror;
        for action in [
            Camera::Shape(PipShape::Squircle),
            Camera::Size(PipSize::Large),
            Camera::Mirror,
        ] {
            invoke(&s, Action::Webcam(action)).unwrap();
        }
        let style = *s.flags.pip_style.lock().unwrap();
        assert_eq!(
            (style.shape, style.size, style.mirror),
            (PipShape::Squircle, PipSize::Large, !mirror)
        );
        assert!(!s.flags.webcam_frame.is_active());
        assert!(s.ui.webcam_session.borrow().is_none() && s.ui.webcam_preview.borrow().is_none());
        s.ui.interactive.set(false);
        let key = |k: VIRTUAL_KEY| {
            SendMessageW(p.hwnd(), WM_KEYDOWN, Some(WPARAM(k.0 as usize)), None);
        };
        click(h, 31);
        key(VK_DOWN);
        key(VK_RIGHT);
        key(VK_RETURN);
        assert!(s.flags.direct_mp4.load(Ordering::Acquire));
        key(VK_RIGHT);
        key(VK_SPACE);
        assert_eq!(s.fps.get(), 15);
        key(VK_ESCAPE);
        assert!(!p.is_open());
        click(h, 38);
        assert!(s.flags.follow_enabled.load(Ordering::Acquire));
        click(h, 41);
        invoke(&s, Action::Command(ID_AUTO_ZOOM)).unwrap();
        assert!(s.flags.auto_zoom_enabled.load(Ordering::Acquire));
        assert!(!s.flags.direct_mp4.load(Ordering::Acquire));
        invoke(&s, Action::Command(ID_DELAY_3S)).unwrap();
        invoke(&s, Action::Command(ID_FULLSCREEN)).unwrap();
        assert!(s.fullscreen() && !s.flags.follow_enabled.load(Ordering::Acquire));
        assert_eq!(s.more_count(), 3);
        invoke(&s, Action::Command(ID_REGION)).unwrap();
        assert_eq!(s.active_rect(), s.rect);
        assert_eq!(s.more_count(), 2);
        assert_eq!(bounds(h), original);
        let last = p.hwnd();
        drop(window);
        assert!(!IsWindow(Some(last)).as_bool() && !IsWindow(Some(tip)).as_bool());
    }
}

#[test]
fn countdown_cancel_and_delay_off_keep_preview_and_return_same_slots_to_ready() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let s = fixture();
        s.ui.interactive.set(true);
        let win = dialog(&s);
        let h = win.0;
        click(h, 22);
        invoke(&s, Action::Preset(FramePreset::FullHd1080)).unwrap();
        assert!(!s.fullscreen());
        assert_eq!(s.active_rect(), s.work);
        let slots = || STRIP_RECTS.map(|(id, ..)| bounds(GetDlgItem(Some(h), id).unwrap()));
        let original = slots();
        let preview =
            webcam_preview::WebcamPreview::spawn(h, s.active_rect(), s.flags.clone()).unwrap();
        let preview_hwnd = preview.hwnd();
        s.ui.webcam_preview.replace(Some(std::rc::Rc::new(preview)));
        s.flags.webcam_frame.set_active(true);
        click(h, 29);
        for exit in ["ring", "cta", "switch"] {
            click(h, 12);
            assert_eq!(s.phase(), Phase::Countdown);
            assert_eq!(slots(), original);
            assert!(s.ui.countdown_enabled.get());
            for id in [22, 31, 41, 13] {
                assert!(!IsWindowEnabled(GetDlgItem(Some(h), id).unwrap()).as_bool());
            }
            let ring = s.ui.countdown_overlay.borrow().as_ref().unwrap().hwnd();
            match exit {
                "ring" => {
                    SendMessageW(ring, WM_LBUTTONDOWN, None, None);
                    let mut msg = MSG::default();
                    let cancel = countdown::MSG_COUNTDOWN_CANCEL;
                    assert!(PeekMessageW(&mut msg, Some(h), cancel, cancel, PM_REMOVE).as_bool());
                    DispatchMessageW(&msg);
                }
                "cta" => click(h, 12),
                _ => click(h, 29),
            }
            assert_eq!(s.phase(), Phase::Ready, "{exit}");
            assert!(!IsWindow(Some(ring)).as_bool());
            assert_eq!(slots(), original);
            assert!(s.flags.webcam_frame.is_active(), "{exit}");
            assert!(IsWindow(Some(preview_hwnd)).as_bool(), "{exit}");
            assert_eq!(s.ui.countdown_enabled.get(), exit != "switch");
        }
    });
}
