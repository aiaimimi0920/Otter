//! Own the protected input and decoration HWNDs for one selection.
use super::*;
pub(super) fn select_with_targets(
    screen: RECT,
    windows: Vec<RECT>,
    targets: Vec<crate::desktop::capture_windows::Candidate>,
    last: Option<crate::capture_last_region::Last>,
    visible: bool,
    purpose: Purpose,
    ready: impl FnOnce(HWND),
) -> Result<Option<(RECT, Intent, bool)>> {
    select_capture_with_targets(screen, windows, targets, last, visible, purpose, ready)
        .map(|s| s.map(|(c, whole)| (c.screen, c.intent, whole)))
}
pub(super) fn select_capture_with_targets(
    screen: RECT,
    windows: Vec<RECT>,
    targets: Vec<crate::desktop::capture_windows::Candidate>,
    last: Option<crate::capture_last_region::Last>,
    visible: bool,
    purpose: Purpose,
    ready: impl FnOnce(HWND),
) -> Result<
    Option<(
        crate::desktop::capture_boolean_mask_delivery::SelectedCapture,
        bool,
    )>,
> {
    select_capture_with_preset(
        screen,
        windows,
        targets,
        crate::capture_last_region::RecentRegions::from_single(last),
        None,
        visible,
        purpose,
        None,
        ready,
    )
}
pub(in crate::desktop) fn select_capture_with_preset(
    screen: RECT,
    windows: Vec<RECT>,
    targets: Vec<crate::desktop::capture_windows::Candidate>,
    regions: crate::capture_last_region::RecentRegions,
    prefill: Option<crate::capture_last_region::Last>,
    visible: bool,
    purpose: Purpose,
    preset_intent: Option<Intent>,
    ready: impl FnOnce(HWND),
) -> Result<
    Option<(
        crate::desktop::capture_boolean_mask_delivery::SelectedCapture,
        bool,
    )>,
> {
    let width = screen
        .right
        .checked_sub(screen.left)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid selection width"))?;
    let height = screen
        .bottom
        .checked_sub(screen.top)
        .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid selection height"))?;
    crate::desktop::capture::validate_region(screen.left, screen.top, width, height)?;
    let origin = POINT {
        x: screen.left,
        y: screen.top,
    };
    let _paint = crate::desktop::buffered_paint::Session::new()?;
    let window_targets = targets.clone();
    let state = Selection {
        purpose,
        whole: Cell::new(false),
        clicked_window: Cell::new(false),
        element: std::cell::RefCell::new(element::Hover::new(targets)),
        intent: Cell::new(preset_intent.unwrap_or(Intent::Pin)),
        cycle: std::cell::RefCell::new(cycle::CycleState::new(regions, prefill)),
        adjusting: Cell::new(false),
        delay: Cell::new(delay::Seconds::default()),
        hud: Default::default(),
        origin,
        model: Cell::new(crate::desktop::capture_selection::Selection::new(
            width as u32,
            height as u32,
        )),
        windows: crate::desktop::capture_windows::local_rectangles(
            windows,
            origin,
            width as u32,
            height as u32,
        ),
        hover: Cell::new(None),
        press: Cell::new(None),
        pointer: Cell::new(None),
        last_motion: Cell::new(None),
        color: Cell::new(None),
        done: Cell::new(false),
        accepted: Cell::new(false),
        failed: Cell::new(false),
        outline: Cell::new(HWND::default()),
        dim: Cell::new(HWND::default()),
        boolean: std::cell::RefCell::new(boolean_ctrl::Controller::new(width, height)),
    };
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            style: if purpose.window_or_region() {
                CS_DBLCLKS
            } else {
                Default::default()
            },
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: w!("Otter.Native.ReleaseRegion"),
            hCursor: LoadCursorW(None, IDC_CROSS)?,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(Error::from_win32());
        }
        let _class = Class(instance);
        let create = |extra, owner| {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | extra,
                class.lpszClassName,
                &HSTRING::from(purpose.title()),
                WS_POPUP,
                screen.left,
                screen.top,
                width,
                height,
                owner,
                None,
                Some(instance),
                Some((&state as *const Selection).cast()),
            )
            .map(Window)
        };
        let input = create(WINDOW_EX_STYLE::default(), None)?;
        // alpha=1 preserves hits over the entire input surface while the live desktop remains visible; do not punch transparent-color holes that let presses escape.
        SetLayeredWindowAttributes(input.0, COLORREF(0), 1, LWA_ALPHA)?;
        let outline = create(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE, Some(input.0))?;
        state.outline.set(outline.0);
        SetLayeredWindowAttributes(outline.0, paint::KEY, 255, LWA_COLORKEY)?;
        for window in [input.0, outline.0] {
            // These monitor-sized popups are selectors, not fullscreen apps. Opt out before
            // either is shown so Explorer doesn't lower the taskbar and expose windows behind it.
            SetPropW(window, NON_RUDE, Some(HANDLE(1usize as *mut _)))?;
            SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE)?;
            let _ = windows::Win32::UI::Input::Ime::ImmAssociateContext(
                window,
                windows::Win32::UI::Input::Ime::HIMC::default(),
            );
        }
        let previous_foreground = GetForegroundWindow();
        if visible {
            state.hud.install(input.0)?;
            if let Some(hud) = state.hud.get() {
                if purpose == Purpose::Ordinary {
                    hud.use_boolean_tab();
                }
                if !cycle::apply_prefill(&state, hud.displays()) {
                    return Ok(None);
                }
            }
            let _ = ShowWindow(input.0, SW_SHOW);
            let _ = ShowWindow(outline.0, SW_SHOWNOACTIVATE);
            let _ = SetForegroundWindow(input.0);
            if GetForegroundWindow() == input.0 && GetFocus() != input.0 {
                let _ = SetFocus(Some(input.0));
            }
            state.hud.prime(input.0, &state.pointer, origin);
            state.hover.set(
                state
                    .pointer
                    .get()
                    .and_then(|p| crate::desktop::capture_windows::pick(&state.windows, p)),
            );
            if let Some(p) = state.pointer.get() {
                element::moved(input.0, &state, p);
            }
        } else if state.cycle.borrow().has_prefill() {
            let displays = crate::desktop::capture_monitors::snapshot()?;
            if !cycle::apply_prefill(&state, &displays) {
                return Ok(None);
            }
        }
        ready(input.0);
        let mut message = MSG::default();
        while !state.done.get() {
            let result = GetMessageW(&mut message, None, 0, 0).0;
            if result == -1 {
                return Err(Error::from_win32());
            }
            if result == 0 {
                PostQuitMessage(message.wParam.0 as i32);
                break;
            }
            if !(message.hwnd == input.0 && (WM_KEYFIRST..=WM_KEYLAST).contains(&message.message)) {
                let _ = TranslateMessage(&message);
            }
            DispatchMessageW(&message);
        }
        if GetCapture() == input.0 {
            let _ = ReleaseCapture();
        }
        if let Some(h) = state.hud.get() {
            h.hide();
        }
        if let Some((point, base)) = state.color.get() {
            let _ = ShowWindow(outline.0, SW_HIDE);
            if !state.dim.get().is_invalid() {
                let _ = ShowWindow(state.dim.get(), SW_HIDE);
            }
            let _ = ShowWindow(input.0, SW_HIDE);
            windows::Win32::Graphics::Dwm::DwmFlush()?;
            let sample =
                crate::desktop::capture::region(origin.x + point.x, origin.y + point.y, 1, 1)?;
            let rgb = crate::desktop::capture_pixel::rgb(&sample, POINT::default()).unwrap();
            crate::desktop::capture_loupe_window::copy_sample(
                input.0,
                rgb,
                state.hud.get().map(|h| h.format()).unwrap_or_default(),
                base,
            )?;
        }
        if visible
            && (state.accepted.get()
                || matches!(
                    preset_intent,
                    Some(Intent::SilentOcr | Intent::QuickSave | Intent::QuickAccess)
                ))
            && GetForegroundWindow() == input.0
            && IsWindow(Some(previous_foreground)).as_bool()
        {
            let _ = SetForegroundWindow(previous_foreground);
        }
        drop(outline);
        // The input owns and destroys the lazily created dim popup.
        drop(input);
        crate::desktop::capture_region::drawing::clear_cached_resources();
    }
    if state.failed.get() {
        return Err(Error::new(E_FAIL, "Cannot paint realtime selection"));
    }
    if !state.accepted.get() {
        return Ok(None);
    }
    if state.purpose == Purpose::Ordinary && state.boolean.borrow().active {
        let ctrl = state.boolean.borrow();
        let evaluated = ctrl.region.evaluate(None);
        let Some([l, t, r, b]) = evaluated.outer_bounds else {
            return Ok(None);
        };
        let screen = crate::desktop::capture_crop::screen_rectangle(
            origin,
            RECT {
                left: l,
                top: t,
                right: r,
                bottom: b,
            },
        )?;
        let boolean_mask = evaluated
            .is_non_rectangular()
            .then_some((evaluated, ctrl.gap));
        return Ok(Some((
            crate::desktop::capture_boolean_mask_delivery::SelectedCapture {
                screen,
                intent: state.intent.get(),
                boolean_mask,
                window_target: None,
            },
            false,
        )));
    }
    state
        .model
        .get()
        .rect
        .map(|rect| crate::desktop::capture_crop::screen_rectangle(origin, rect))
        .transpose()
        .map(|r| {
            r.map(|r| {
                let mut selected =
                    crate::desktop::capture_boolean_mask_delivery::SelectedCapture::plain(
                        r,
                        state.intent.get(),
                    );
                if state.purpose == Purpose::Ordinary && state.clicked_window.get() {
                    selected.window_target =
                        crate::desktop::capture_window_clean::resolve_candidate(
                            &window_targets,
                            screen,
                            r,
                        );
                }
                (selected, state.whole.get())
            })
        })
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
pub(in crate::desktop) fn select_ordinary_test_preset(
    screen: RECT,
    preset_intent: Option<Intent>,
    ready: impl FnOnce(HWND),
) -> Result<
    Option<(
        crate::desktop::capture_boolean_mask_delivery::SelectedCapture,
        bool,
    )>,
> {
    select_capture_with_preset(
        screen,
        vec![],
        vec![],
        crate::capture_last_region::RecentRegions::new(),
        None,
        false,
        Purpose::Ordinary,
        preset_intent,
        ready,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    unsafe fn cancel_if_unfinished(hwnd: HWND) {
        let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection);
        if !state.done.get() {
            SendMessageW(hwnd, WM_CLOSE, None, None);
        }
    }
    #[test]
    fn recording_double_click_preserves_top_window_intent_on_private_selector() {
        for (purpose, key) in [
            (Purpose::Recording, "record-select-title"),
            (Purpose::Tutorial, "capture-region-tutorial-title"),
        ] {
            check_target_selection(purpose, key);
        }
    }
    fn check_target_selection(purpose: Purpose, key: &str) {
        crate::desktop::workspace_window_fixture::with_private_desktop(|| unsafe {
            let a = RECT {
                left: -250,
                top: -60,
                right: -190,
                bottom: -20,
            };
            let b = RECT {
                left: -270,
                top: -80,
                right: -170,
                bottom: 0,
            };
            let picked = select_with_targets(
                RECT {
                    left: -300,
                    top: -100,
                    right: 0,
                    bottom: 100,
                },
                vec![a, b],
                vec![],
                None,
                false,
                purpose,
                |hwnd| {
                    assert_ne!(GetClassLongW(hwnd, GCL_STYLE) & CS_DBLCLKS.0, 0, "{key}");
                    let mut buf = [0; 256];
                    let len = GetWindowTextW(hwnd, &mut buf) as usize;
                    assert_eq!(
                        String::from_utf16(&buf[..len]).unwrap(),
                        crate::ui_text::text(key)
                    );
                    let click = Some(LPARAM(60 | (50 << 16)));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), click);
                    SendMessageW(hwnd, WM_LBUTTONUP, None, click);
                    SendMessageW(hwnd, WM_LBUTTONDBLCLK, None, click);
                    cancel_if_unfinished(hwnd);
                },
            )
            .unwrap()
            .unwrap();
            assert_eq!((picked.0, picked.2), (a, true), "{key}");
            // The identical rectangle is not window authority when dragged.
            // Messages stay on the private desktop, not the input desktop.
            let fixed = select_with_targets(
                RECT {
                    left: -300,
                    top: -100,
                    right: 0,
                    bottom: 100,
                },
                vec![a, b],
                vec![],
                None,
                false,
                purpose,
                |hwnd| {
                    let start = Some(LPARAM(50 | (40 << 16)));
                    let end = Some(LPARAM(110 | (80 << 16)));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), start);
                    SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), end);
                    SendMessageW(hwnd, WM_LBUTTONUP, None, end);
                    cancel_if_unfinished(hwnd);
                },
            )
            .unwrap()
            .unwrap();
            assert_eq!((fixed.0, fixed.2), (a, false), "{key}");
        });
    }

    #[test]
    fn ctrl_c_during_ordinary_region_drag_commits_copy_intent_immediately() {
        crate::desktop::workspace_window_fixture::with_private_input_desktop(|| unsafe {
            struct Restore([u8; 256]);
            impl Drop for Restore {
                fn drop(&mut self) {
                    unsafe { SetKeyboardState(&self.0).unwrap() };
                }
            }
            let mut original = [0u8; 256];
            GetKeyboardState(&mut original).unwrap();
            let _restore = Restore(original);
            let mut ctrl = [0u8; 256];
            ctrl[VK_CONTROL.0 as usize] = 0x80;
            SetKeyboardState(&ctrl).unwrap();

            let picked = select_with_targets(
                RECT {
                    left: -300,
                    top: -100,
                    right: 0,
                    bottom: 100,
                },
                vec![],
                vec![],
                None,
                false,
                Purpose::Ordinary,
                |hwnd| {
                    let start = Some(LPARAM(50 | (40 << 16)));
                    let end = Some(LPARAM(110 | (80 << 16)));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), start);
                    SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x43)), Some(LPARAM(0)));
                    let state = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Selection);
                    assert!(
                        !state.done.get(),
                        "zero-area drag must not commit before moving"
                    );
                    SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(9)), end);
                    assert!(state.model.get().is_dragging());
                    SendMessageW(hwnd, WM_KEYDOWN, Some(WPARAM(0x43)), Some(LPARAM(0)));
                    assert!(state.done.get() && state.accepted.get());
                    assert_ne!(GetCapture(), hwnd);
                    cancel_if_unfinished(hwnd);
                },
            )
            .unwrap()
            .unwrap();
            assert_eq!(
                picked,
                (
                    RECT {
                        left: -250,
                        top: -60,
                        right: -190,
                        bottom: -20,
                    },
                    Intent::CopyOnly,
                    false,
                )
            );
        });
    }
}
