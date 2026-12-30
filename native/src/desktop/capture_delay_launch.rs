//! One modal launcher. Its HWND and guards retire before either selector or countdown starts.
use super::*;
use otter_core::wave3_prefs::{DelayCaptureMode as Mode, DelayCapturePrefs as Prefs};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent,
    TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL, VK_SHIFT,
};
#[path = "capture_delay_hud.rs"]
mod paint;
#[path = "capture_delay_seconds.rs"]
mod seconds;
use seconds::Seconds;
const BLUR: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Freeze,
    Region,
    Minus,
    Value,
    Plus,
    Start,
    Close,
}
const ZONES: [(Hit, i32, i32); 7] = [
    (Hit::Freeze, 6, 86),
    (Hit::Region, 86, 166),
    (Hit::Minus, 180, 204),
    (Hit::Value, 204, 240),
    (Hit::Plus, 240, 264),
    (Hit::Start, 272, 334),
    (Hit::Close, 336, 364),
];
const PAD: i32 = 8;
fn hit(lp: LPARAM, dpi: u32) -> Option<Hit> {
    let x = lp.0 as i16 as i32;
    let y = (lp.0 >> 16) as i16 as i32;
    let s = |v| crate::capture_loupe_layout::scale(PAD + v, dpi);
    if !(s(5)..s(37)).contains(&y) {
        return None;
    }
    ZONES
        .into_iter()
        .find(|&(_, l, r)| (s(l)..s(r)).contains(&x))
        .map(|v| v.0)
}
struct Editor {
    mode: Mode,
    seconds: Seconds,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    result: Option<bool>,
    drag_start: Option<f32>,
}
impl Editor {
    fn new(p: Prefs) -> Self {
        Self {
            mode: p.mode,
            seconds: Seconds::new(p.seconds),
            drag_start: None,
            hover: None,
            pressed: None,
            result: None,
        }
    }
    fn click(&mut self, h: Hit) {
        if h != Hit::Value {
            self.seconds.finish();
        }
        match h {
            Hit::Freeze => self.mode = Mode::DelayThenFreeze,
            Hit::Region => self.mode = Mode::RegionFirst,
            Hit::Minus => self.seconds.step(false),
            Hit::Plus => self.seconds.step(true),
            Hit::Value => self.seconds.select_all(),
            Hit::Start => self.result = Some(true),
            Hit::Close => self.result = Some(false),
        }
    }
    fn key(&mut self, vk: usize, shift: bool, ctrl: bool) {
        match vk {
            9 => self.click(if self.mode == Mode::RegionFirst {
                Hit::Freeze
            } else {
                Hit::Region
            }),
            13 => self.click(Hit::Start),
            27 => self.click(Hit::Close),
            _ => {
                self.seconds.key(vk, shift, ctrl);
            }
        }
    }
    fn wheel(&mut self, delta: i16) {
        if delta != 0 {
            self.click(if delta > 0 { Hit::Plus } else { Hit::Minus });
        }
    }
    fn value(&self) -> Option<Prefs> {
        (self.result == Some(true)).then_some(Prefs {
            mode: self.mode,
            seconds: self.seconds.value(),
        })
    }
}
// Switching apps must not dismiss the launcher. End inline editing on the pump,
// not inside the synchronous activation callback.
unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    match msg {
        WM_ACTIVATE if wp.0 as u16 == WA_INACTIVE as u16 => {
            let _ = PostMessageW(Some(hwnd), BLUR, WPARAM(0), LPARAM(0));
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(hwnd, Some(procedure), id);
            let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

pub(super) unsafe fn show(owner: HWND, state: &State) -> Result<Option<Prefs>> {
    let mut cursor = POINT::default();
    GetCursorPos(&mut cursor)?;
    run(owner, state, cursor, |_| {})
}

unsafe fn run(
    owner: HWND,
    state: &State,
    cursor: POINT,
    ready: impl FnOnce(HWND),
) -> Result<Option<Prefs>> {
    let Some(_guard) = crate::desktop::file_dialog::Guard::begin(&state.file_dialog) else {
        return Ok(None);
    };
    let mut editor = Editor::new(state.delay_capture_prefs.get());
    let (work, dpi) = overlay::placement(cursor)?;
    let s = |v| crate::capture_loupe_layout::scale(v, dpi);
    let pos = POINT {
        x: work.left + (work.right - work.left - s(368)) / 2 - s(PAD),
        y: work.top + s(16) - s(PAD),
    };
    let mut prev = GetForegroundWindow();
    let win = Window(CreateWindowExW(
        WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
        w!("STATIC"),
        &HSTRING::from(crate::ui_text::text("tray-delay")),
        WS_POPUP | WINDOW_STYLE(0x0100),
        pos.x,
        pos.y,
        1,
        1,
        None,
        None,
        None,
        None,
    )?);
    let hwnd = win.0;
    SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)?;
    SetWindowSubclass(hwnd, Some(procedure), 1, 0).ok()?;
    let surface = paint::Surface::new(dpi, pos)?;
    surface.present(hwnd, &editor)?;
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    if GetForegroundWindow() == hwnd && GetFocus() != hwnd {
        let _ = SetFocus(Some(hwnd));
    }
    ready(hwnd);
    let mut m = MSG::default();
    while editor.result.is_none()
        && IsWindow(Some(hwnd)).as_bool()
        && IsWindow(Some(owner)).as_bool()
        && !state.exit_requested.get()
        && !state.session_end.paused()
    {
        match GetMessageW(&mut m, None, 0, 0).0 {
            -1 => return Err(Error::from_win32()),
            0 => {
                PostQuitMessage(m.wParam.0 as i32);
                break;
            }
            _ => {}
        }
        if m.message == WM_DISPLAYCHANGE || m.message == WM_QUERYENDSESSION {
            editor.result = Some(false);
        }
        if m.hwnd != hwnd {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
            continue;
        }
        let target = hit(m.lParam, dpi);
        let x = (m.lParam.0 as i16 as f32) * 96. / dpi as f32 - PAD as f32;
        match m.message {
            WM_CLOSE | WM_DPICHANGED => break,
            BLUR => {
                prev = HWND::default();
                editor.seconds.finish();
                editor.hover = None;
                editor.pressed = None;
                editor.drag_start = None;
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
            }
            WM_KEYDOWN => editor.key(
                m.wParam.0,
                GetKeyState(VK_SHIFT.0 as _) < 0,
                GetKeyState(VK_CONTROL.0 as _) < 0,
            ),
            WM_MOUSEWHEEL => editor.wheel((m.wParam.0 >> 16) as i16),
            WM_MOUSEMOVE => {
                if target == Some(Hit::Value) {
                    if let Ok(cursor) = LoadCursorW(None, IDC_IBEAM) {
                        SetCursor(Some(cursor));
                    }
                }
                let dragging = GetCapture() == hwnd
                    && editor
                        .drag_start
                        .is_some_and(|start| (x - start).abs() >= 2.);
                if dragging {
                    let start = editor.drag_start.unwrap();
                    editor.seconds.point(start, false);
                    editor.seconds.point(x, true);
                }
                if !dragging && editor.hover == target {
                    continue;
                }
                if editor.hover.is_none() {
                    let _ = TrackMouseEvent(&mut TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        ..Default::default()
                    });
                }
                editor.hover = target;
            }
            windows::Win32::UI::Controls::WM_MOUSELEAVE => editor.hover = None,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                if GetFocus() != hwnd {
                    let _ = SetFocus(Some(hwnd));
                }
                editor.pressed = target;
                editor.drag_start = None;
                if target == Some(Hit::Value) {
                    if editor.seconds.editing && m.message != WM_LBUTTONDBLCLK {
                        editor.seconds.point(x, false);
                    } else {
                        editor.click(Hit::Value);
                    }
                    editor.drag_start = Some(x);
                } else {
                    editor.seconds.finish();
                }
                SetCapture(hwnd);
            }
            WM_LBUTTONUP if GetCapture() == hwnd => {
                let _ = ReleaseCapture();
                editor.drag_start = None;
                if let Some(h) = editor
                    .pressed
                    .take()
                    .filter(|&h| h != Hit::Value && Some(h) == target)
                {
                    editor.click(h);
                }
            }
            _ => {
                DispatchMessageW(&m);
                continue;
            }
        }
        if editor.result.is_none() && IsWindow(Some(hwnd)).as_bool() {
            surface.present(hwnd, &editor)?;
        }
    }
    if GetCapture() == hwnd {
        let _ = ReleaseCapture();
    }
    if GetForegroundWindow() == hwnd && !prev.is_invalid() && IsWindow(Some(prev)).as_bool() {
        let _ = SetForegroundWindow(prev);
    }
    Ok(editor.value())
}
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn capture_delay_launch_input_and_commit() {
    let mut e = Editor::new(Prefs::default());
    for (k, n) in [
        (48, 3),
        (57, 9),
        (57, 99),
        (38, 99),
        (8, 9),
        (40, 8),
        (97, 1),
        (40, 1),
    ] {
        e.key(k, false, false);
        assert_eq!(e.seconds.value(), n, "key {k}");
    }
    e.wheel(120);
    e.key(9, false, false);
    e.key(13, false, false);
    assert_eq!(
        e.value(),
        Some(Prefs {
            mode: Mode::RegionFirst,
            seconds: 2
        })
    );
    let mut cancel = Editor::new(Prefs::default());
    cancel.key(27, false, false);
    assert_eq!(cancel.value(), None);
    assert_eq!(cancel.result, Some(false));
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn capture_delay_launch_private_window_releases_modal_before_return() {
    crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
        let owner = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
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
        let state = State::new(None, false).unwrap();
        for key in [13, 27] {
            let mut launched = HWND::default();
            let result = run(owner.0, &state, POINT::default(), |hwnd| {
                launched = hwnd;
                assert!(state.file_dialog.get());
                let mut affinity = 0;
                GetWindowDisplayAffinity(hwnd, &mut affinity).unwrap();
                assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
                // Lose activation to another window, then click back into the digits.
                SendMessageW(hwnd, WM_ACTIVATE, Some(WPARAM(WA_INACTIVE as usize)), None);
                PostMessageW(Some(hwnd), WM_RBUTTONDOWN, WPARAM(0), LPARAM(0)).unwrap();
                let (_, dpi) = overlay::placement(POINT::default()).unwrap();
                let s = |v| crate::capture_loupe_layout::scale(v + PAD, dpi) as isize;
                for msg in [WM_LBUTTONDOWN, WM_LBUTTONUP] {
                    PostMessageW(Some(hwnd), msg, WPARAM(0), LPARAM(s(222) | s(21) << 16)).unwrap();
                }
                for k in [0x2e, 0x32, 0x35, 0x25, 8, 9, key] {
                    PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(k), LPARAM(0)).unwrap();
                }
            })
            .unwrap();
            assert_eq!(
                result,
                (key == 13).then_some(Prefs {
                    mode: Mode::RegionFirst,
                    seconds: 5
                })
            );
            assert!(!IsWindow(Some(launched)).as_bool() && !state.file_dialog.get());
        }
    });
}
