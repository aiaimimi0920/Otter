//! The applied theme for host surfaces and neuro-mini controls on the UI thread.
//! Keep draft preferences local to their own window until Apply succeeds.
use neuro_mini_ui::theme::{Graphite, Preference};
use std::cell::{Cell, RefCell};
use windows::core::w;
use windows::Win32::Foundation::{ERROR_SUCCESS, HWND};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::Controls::SetWindowTheme;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
};

#[path = "modeless_theme.rs"]
pub mod modeless;

thread_local! {
    static MODE: Cell<Preference> = const { Cell::new(Preference::Dark) };
    static THEME: Cell<Graphite> = const { Cell::new(Graphite::Dark) };
    static REFRESH_HOOKS: RefCell<Vec<fn()>> = const { RefCell::new(Vec::new()) };
}

pub fn resolve(mode: Preference) -> Graphite {
    if mode != Preference::System {
        return mode.resolve(Graphite::Dark);
    }
    let mut light = 0u32;
    let mut size = 4;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if result == ERROR_SUCCESS && size == 4 && light == 1 {
        Graphite::Light
    } else {
        Graphite::Dark
    }
}

pub fn register_refresh(hook: fn()) {
    REFRESH_HOOKS.with_borrow_mut(|hooks| {
        if !hooks
            .iter()
            .any(|&existing| existing as usize == hook as usize)
        {
            hooks.push(hook);
        }
    });
}

pub unsafe fn high_contrast_enabled() -> bool {
    let mut contrast = HIGHCONTRASTW {
        cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    SystemParametersInfoW(
        SPI_GETHIGHCONTRAST,
        contrast.cbSize,
        Some((&mut contrast as *mut HIGHCONTRASTW).cast()),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    )
    .is_ok()
        && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
}

pub unsafe fn scrollbar_theme(hwnd: HWND) {
    let scheme = if high_contrast_enabled() {
        windows::core::PCWSTR::null()
    } else {
        match current() {
            Graphite::Light => w!("Explorer"),
            Graphite::Dark => w!("DarkMode_Explorer"),
        }
    };
    let _ = SetWindowTheme(hwnd, scheme, None);
}

pub fn current() -> Graphite {
    THEME.get()
}

pub fn publish(mode: Preference) {
    if MODE.replace(mode) != mode {
        apply(resolve(mode));
    }
}

pub fn system_changed() {
    if MODE.get() == Preference::System {
        apply(resolve(Preference::System));
    }
}

fn apply(next: Graphite) {
    if THEME.replace(next) == next {
        return;
    }
    let hooks = REFRESH_HOOKS.with_borrow(Clone::clone);
    for hook in hooks {
        hook();
    }
    modeless::refresh();
    projection::repaint();
}

#[cfg(any(test, feature = "test-support"))]
#[path = "panel_theme_tests.rs"]
pub mod samples;
pub use projection::*;

mod projection {
    use super::{current, system_changed};
    use neuro_mini_ui::{theme::Graphite, ListOption, MenuItem};
    use std::{
        cell::RefCell,
        rc::{Rc, Weak},
    };
    use windows::{
        core::Result,
        Win32::Foundation::{HWND, RECT},
    };

    thread_local! {
        // Only handles with the toolbar subclass installed; removed on WM_NCDESTROY.
        static BARS: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
        static PANELS: RefCell<Vec<Weak<dyn Themed>>> = const { RefCell::new(Vec::new()) };
    }

    pub trait Themed {
        // Only called on the UI thread. Implementations must reject retired HWNDs.
        unsafe fn repaint(&self, theme: Graphite) -> Result<()>;
    }

    impl Themed for neuro_mini_ui::PropertyPanel {
        unsafe fn repaint(&self, theme: Graphite) -> Result<()> {
            if self.window().is_some() {
                self.set_theme(theme)?;
            }
            Ok(())
        }
    }

    // The host retains sole ownership, including cached hidden panels. Never retain an HWND
    // after its owner dies, or hold a registry borrow across a synchronous Win32 callback.
    pub unsafe fn watch<T: Themed + 'static>(panel: &Rc<T>) -> Result<()> {
        system_changed();
        panel.repaint(current())?;
        let weak: Weak<dyn Themed> = Rc::<T>::downgrade(panel);
        PANELS.with_borrow_mut(|items| {
            items.retain(|p| p.strong_count() != 0 && !p.ptr_eq(&weak));
            items.push(weak);
        });
        Ok(())
    }

    pub fn repaint() {
        // Redraw and tooltip messages may reenter the UI. Do not keep a registry borrow.
        let bars = BARS.with_borrow(Clone::clone);
        for panel in bars {
            if BARS.with_borrow(|bars| bars.contains(&panel)) {
                if let Err(err) = unsafe { current().style_toolbar(panel) } {
                    eprintln!("native-strip-theme: {err}");
                }
            }
        }
        for target in PANELS.with_borrow(Clone::clone) {
            if let Some(panel) = target.upgrade() {
                if let Err(err) = unsafe { panel.repaint(current()) } {
                    eprintln!("native-panel-theme: {err}");
                }
            }
        }
    }

    pub unsafe fn attach(panel: HWND) -> Result<()> {
        // System notifications may have arrived while no strip was open.
        system_changed();
        current().style_toolbar(panel)?;
        BARS.with_borrow_mut(|bars| bars.push(panel));
        Ok(())
    }

    pub fn detach(panel: HWND) {
        BARS.with_borrow_mut(|bars| bars.retain(|&bar| bar != panel));
    }

    pub unsafe fn track_menu(
        owner: HWND,
        anchor: RECT,
        items: Vec<MenuItem>,
        quiet: bool,
    ) -> Result<Option<u16>> {
        current().track_menu(owner, anchor, items, quiet)
    }
    pub unsafe fn track_list(
        owner: HWND,
        anchor: RECT,
        items: Vec<String>,
        selected: Option<usize>,
    ) -> Result<Option<usize>> {
        current().track_list(owner, anchor, items, selected)
    }
    pub unsafe fn track_options(
        owner: HWND,
        anchor: RECT,
        items: Vec<ListOption>,
    ) -> Result<Option<usize>> {
        current().track_options(owner, anchor, items)
    }
}

// Exercise the actual host-owned HWNDs on the test's private desktop. Never read screen pixels.
#[cfg(any(test, feature = "test-support"))]
pub unsafe fn verify_pair(panel: windows::Win32::Foundation::HWND, name: &str) {
    use neuro_mini_ui::theme::{Graphite, Preference};
    use windows::Win32::{
        Foundation::*,
        Graphics::{Direct2D::Common::D2D_SIZE_U, Gdi::*},
        UI::{HiDpi::GetDpiForWindow, WindowsAndMessaging::*},
    };
    let props = neuro_mini_ui::property_window(panel).unwrap();
    let bounds = |window| {
        let mut r = RECT::default();
        GetWindowRect(window, &mut r).unwrap();
        r
    };
    let before = [panel, props].map(bounds);
    for (mode, theme) in [
        (Preference::Dark, Graphite::Dark),
        (Preference::Light, Graphite::Light),
    ] {
        publish(mode);
        assert_eq!(neuro_mini_ui::property_window(panel), Some(props));
        assert_eq!([panel, props].map(bounds), before);
        for (window, part, inset) in [(panel, "tools", 4), (props, "properties", 2)] {
            let mut area = RECT::default();
            GetClientRect(window, &mut area).unwrap();
            let size = D2D_SIZE_U {
                width: area.right as u32,
                height: area.bottom as u32,
            };
            let dib = crate::software_dib::Bitmap::new(size).unwrap();
            let dc = dib.dc();
            // A hidden parent cannot rely on DefWindowProc to print its child tree.
            neuro_mini_ui::paint_batch::window(window, dc, |out| {
                SendMessageW(window, WM_PRINTCLIENT, Some(WPARAM(out.0 as usize)), None);
                Ok(())
            })
            .unwrap();
            let px = |dip: i32| (dip * GetDpiForWindow(window).max(96) as i32 + 48) / 96;
            assert_eq!(
                GetPixel(dc, px(inset), px(18)).0.swap_bytes() >> 8,
                theme.colors().panel,
                "{name} {part} {theme:?}"
            );
            let mut bytes = vec![0; (size.width * size.height * 4) as usize];
            dib.copy_into(&mut bytes).unwrap();
            // Allow antialiasing, but a blank panel must not pass as a rendered strip.
            let ink = bytes
                .chunks_exact(4)
                .filter(|p| match theme {
                    Graphite::Dark => p[..3].iter().all(|&v| v > 165),
                    Graphite::Light => p[..3].iter().all(|&v| v < 115),
                })
                .count();
            assert!(ink > 20, "{name} {part} {theme:?} has no foreground");
            if let Some(dir) = std::env::var_os("OTTER_TEST_STRIP_ICON_DIR") {
                let rgb: Vec<_> = bytes
                    .chunks_exact(4)
                    .flat_map(|p| [p[2], p[1], p[0]])
                    .collect();
                let path = std::path::Path::new(&dir).join(format!("{name}-{part}-{theme:?}.png"));
                let mut encoder = png::Encoder::new(
                    std::fs::File::create_new(path).unwrap(),
                    size.width,
                    size.height,
                );
                encoder.set_color(png::ColorType::Rgb);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&rgb)
                    .unwrap();
            }
        }
    }
    publish(Preference::Dark);
}
