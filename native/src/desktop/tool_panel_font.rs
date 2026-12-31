//! Panels own one DPI font; properties store only handles, replacement/destruction releases them, and drawing borrows.
use windows::core::{w, Error, Result};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{
    CreateFontIndirectW, DeleteObject, GetObjectW, GetStockObject, CLEARTYPE_QUALITY,
    DEFAULT_CHARSET, DEFAULT_GUI_FONT, FW_NORMAL, HFONT, HGDIOBJ, LOGFONTW,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, WINDOW_EX_STYLE, WS_POPUP};
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW};
const KEY: windows::core::PCWSTR = w!("Otter.ToolPanel.Font");
struct OwnedFont(HFONT);
impl Drop for OwnedFont {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0 .0));
        }
    }
}
fn height(dpi: u32) -> i32 {
    -(((13 * dpi.max(96) as u64 + 48) / 96).min(i32::MAX as u64) as i32)
}
pub(in crate::desktop) unsafe fn update(hwnd: HWND, dpi: u32) -> Result<()> {
    let old = GetPropW(hwnd, KEY);
    let mut previous = LOGFONTW::default();
    if !old.is_invalid()
        && GetObjectW(
            HGDIOBJ(old.0),
            std::mem::size_of::<LOGFONTW>() as i32,
            Some((&mut previous as *mut LOGFONTW).cast()),
        ) > 0
        && previous.lfHeight == height(dpi)
    {
        return Ok(());
    }
    let mut descriptor = LOGFONTW {
        lfHeight: height(dpi),
        lfWeight: FW_NORMAL.0 as i32,
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };
    for (destination, unit) in descriptor
        .lfFaceName
        .iter_mut()
        .zip("Microsoft YaHei UI".encode_utf16())
    {
        *destination = unit;
    }
    let font = OwnedFont(CreateFontIndirectW(&descriptor));
    if font.0.is_invalid() {
        return Err(Error::from_win32());
    }
    SetPropW(hwnd, KEY, Some(HANDLE(font.0 .0)))?;
    std::mem::forget(font); // The window-property owner is responsible for release from here.
    if !old.is_invalid() {
        let _ = DeleteObject(HGDIOBJ(old.0));
    }
    Ok(())
}
pub(in crate::desktop) unsafe fn object(panel: HWND) -> HGDIOBJ {
    let font = GetPropW(panel, KEY);
    if font.is_invalid() {
        GetStockObject(DEFAULT_GUI_FONT)
    } else {
        HGDIOBJ(font.0)
    }
}
pub(in crate::desktop) unsafe fn release(hwnd: HWND) {
    if let Ok(font) = RemovePropW(hwnd, KEY) {
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dpi_font_reuses_matching_height_and_releases_replaced_handles() {
        unsafe {
            let window = crate::desktop::Window(
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    w!("STATIC"),
                    w!("font fixture"),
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
            update(window.0, 96).unwrap();
            let first = object(window.0);
            update(window.0, 96).unwrap();
            assert_eq!(object(window.0), first);
            update(window.0, 192).unwrap();
            let second = object(window.0);
            assert_ne!(second, first);
            let mut descriptor = LOGFONTW::default();
            assert_eq!(
                GetObjectW(
                    first,
                    std::mem::size_of::<LOGFONTW>() as i32,
                    Some((&mut descriptor as *mut LOGFONTW).cast())
                ),
                0
            );
            assert!(
                GetObjectW(
                    second,
                    std::mem::size_of::<LOGFONTW>() as i32,
                    Some((&mut descriptor as *mut LOGFONTW).cast())
                ) > 0
            );
            assert_eq!(descriptor.lfHeight, -26);
            release(window.0);
            assert!(GetPropW(window.0, KEY).is_invalid());
            assert_eq!(
                GetObjectW(
                    second,
                    std::mem::size_of::<LOGFONTW>() as i32,
                    Some((&mut descriptor as *mut LOGFONTW).cast())
                ),
                0
            );
            release(window.0); // Cleanup is idempotent and never releases the system-default font.
        }
    }
    #[test]
    fn font_height_scales_and_rounds_without_overflow() {
        assert_eq!(
            [0, 96, 144, 192, 240].map(height),
            [-13, -13, -20, -26, -33]
        );
        assert!(height(u32::MAX) < 0);
    }
}
