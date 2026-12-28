//! Small native-menu manager: pairing/approval waits/renewal and independent output processes, without background presentation resources.
use super::*;
use std::{cell::Cell, sync::OnceLock};
use windows::{
    core::{w, HRESULT, PCWSTR},
    Win32::{Graphics::Gdi::InvalidateRect, System::LibraryLoader::GetModuleHandleW},
};
#[path = "tile_manager_menu.rs"]
mod menu;
struct State {
    action: Cell<u32>,
    closed: Cell<bool>,
    bar: menu::Bar,
}
struct Window {
    hwnd: HWND,
    state: Box<State>,
}
impl Window {
    fn take_action(&self) -> Option<u32> {
        // pump may consume commands and closure together; post-destruction pending work cannot authorize independent output startup.
        (!self.state.closed.get()).then(|| self.state.action.replace(0))
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        if !self.state.closed.get() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}
pub(super) fn run(origin: &str, profile: Option<&Path>) -> Result<()> {
    let outputs = crate::tile_outputs::enumerate().map_err(fail)?;
    let window = unsafe { create(&outputs)? };
    unsafe {
        let _ = ShowWindow(window.hwnd, SW_SHOWNOACTIVATE);
    }
    let mut owner = Owner::new();
    while !window.state.closed.get() {
        pump()?;
        let Some(action) = window.take_action() else {
            break;
        };
        if !authorization_action(&window, &mut owner, action, origin, profile)? && action >= 100 {
            if let Some(output) = outputs.get((action - 100) as usize) {
                let mut command = std::process::Command::new(
                    std::env::current_exe().map_err(|_| fail("Tile executable unavailable"))?,
                );
                command.args(["--tile-output", &output.output_id, "--loom", origin]);
                if let Some(profile) = profile {
                    command.arg("--profile").arg(profile);
                }
                use std::os::windows::process::CommandExt;
                let result = command.creation_flags(0x08000000).spawn();
                title(
                    &window,
                    if result.is_ok() {
                        crate::ui_text::text("integration-tile-started")
                    } else {
                        crate::ui_text::text("integration-tile-start-failed")
                    },
                );
            }
        }
        for event in owner.poll() {
            title(
                &window,
                match event {
                    Event::Pairing { .. } => crate::ui_text::text("integration-tile-approve"),
                    Event::Authorized { .. } => crate::ui_text::text("integration-tile-authorized"),
                    Event::Failed { .. } => {
                        crate::ui_text::text("integration-tile-authorization-failed")
                    }
                    _ => "Otter Tile",
                },
            );
        }
        wait(100);
    }
    owner.close();
    while !owner.finished() {
        pump()?;
        owner.poll();
        wait(25);
    }
    Ok(())
}
// Menu intents and actual configuration/Owner share one consumption point; create no authorization tasks after closing.
fn authorization_action(
    window: &Window,
    owner: &mut Owner,
    action: u32,
    origin: &str,
    profile: Option<&Path>,
) -> Result<bool> {
    if window.state.closed.get() || !(1..=3).contains(&action) {
        return Ok(false);
    }
    let action = match action {
        1 => Action::RequestPairing,
        2 => Action::AwaitApproval,
        _ => Action::Renew,
    };
    let result = owner.start(Task::Configured {
        config: config(origin, profile)?,
        action,
    });
    title(
        window,
        if result.is_ok() {
            crate::ui_text::text("integration-tile-wait-authorization")
        } else {
            crate::ui_text::text("integration-tile-authorization-not-started")
        },
    );
    Ok(true)
}
fn title(window: &Window, s: &str) {
    if window.state.closed.get() {
        return;
    }
    let text: Vec<_> = s.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let _ = SetWindowTextW(window.hwnd, PCWSTR(text.as_ptr()));
        if !window.state.closed.get() {
            let _ = InvalidateRect(Some(window.hwnd), None, false);
        }
    }
}
unsafe fn create(outputs: &[crate::tile_outputs::TileOutput]) -> Result<Window> {
    static ONCE: OnceLock<std::result::Result<(), HRESULT>> = OnceLock::new();
    ONCE.get_or_init(|| {
        (|| -> Result<()> {
            if RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: HINSTANCE(GetModuleHandleW(None)?.0),
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                lpszClassName: w!("Otter.Native.TileManager"),
                ..Default::default()
            }) == 0
            {
                Err(Error::from_win32())
            } else {
                Ok(())
            }
        })()
        .map_err(|e| e.code())
    })
    .map_err(Error::from_hresult)?;
    let state = Box::new(State {
        action: Cell::new(0),
        closed: Cell::new(false),
        bar: menu::Bar::new(outputs),
    });
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        w!("Otter.Native.TileManager"),
        w!("Otter Tile"),
        WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        640,
        120,
        None,
        None,
        Some(HINSTANCE(GetModuleHandleW(None)?.0)),
        Some((&*state as *const State).cast()),
    )?;
    let window = Window { hwnd, state };
    chrome::attach(hwnd, menu::refresh)?;
    window.state.bar.install(hwnd)?;
    chrome::size(hwnd, 640, 56, true)?;
    Ok(window)
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (*(lp.0 as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR if lp.0 != 0 => state
            .bar
            .message(hwnd, msg, wp, lp)
            .unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp)),
        WM_DPICHANGED if lp.0 != 0 => {
            if let Err(error) =
                chrome::dpi_changed(hwnd, &*(lp.0 as *const RECT)).and_then(|()| DrawMenuBar(hwnd))
            {
                eprintln!("tile-manager-dpi: {error}");
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            state.action.set((wp.0 & 0xffff) as u32);
            LRESULT(0)
        }
        WM_DESTROY => {
            state.closed.set(true);
            LRESULT(0)
        }
        _ => chrome::message(hwnd, msg, wp, lp, false),
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-surface")))]
#[path = "tile_manager_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tile_native_joint_tests.rs"]
mod joint;
