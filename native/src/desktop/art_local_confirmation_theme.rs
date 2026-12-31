//! Graphite chrome for trusted local Art confirmation.
//! Preserves modeless `SW_SHOWNOACTIVATE` focus non-interference and fail-closed thumbnail drawing.
use super::State;
use crate::desktop::modal_shell::{self, aa, controls::Style};
use crate::ui_text::{self, DisplayLanguage};
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::SystemServices::{SS_CENTER, SS_OWNERDRAW};
use windows::Win32::UI::Controls::{SetWindowTheme, DRAWITEMSTRUCT};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, BS_OWNERDRAW, DS_MODALFRAME, DS_SETFONT, ES_AUTOVSCROLL, ES_MULTILINE, ES_READONLY,
    WM_COMMAND, WM_DRAWITEM, WS_CHILD, WS_CLIPCHILDREN, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

fn footer_y(has_images: bool) -> i32 {
    if has_images {
        292
    } else {
        216
    }
}

pub(super) unsafe fn install(hwnd: HWND) -> windows::core::Result<()> {
    crate::desktop::strip_theme::modeless::attach_with_refresh(hwnd, scroll_theme)?;
    modal_shell::install(hwnd, &[], &[], &[1, 2])?;
    modal_shell::field::install_document(GetDlgItem(Some(hwnd), 101)?)
}

unsafe fn scroll_theme(hwnd: HWND) {
    if let Ok(edit) = GetDlgItem(Some(hwnd), 101) {
        let scheme = match crate::desktop::strip_theme::current() {
            neuro_mini_ui::theme::Graphite::Light => w!("Explorer"),
            neuro_mini_ui::theme::Graphite::Dark => w!("DarkMode_Explorer"),
        };
        let _ = SetWindowTheme(edit, scheme, None);
    }
}

pub(super) unsafe fn handle_chrome(
    hwnd: HWND,
    state: &State,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    mut deny: impl FnMut(),
) -> Option<isize> {
    if msg == WM_COMMAND && (wp.0 & 0xffff) == modal_shell::CLOSE_ID as usize {
        deny();
        return Some(1);
    }
    let has_images = !state.ticket.images.is_empty();
    let card_h = if has_images { 256 } else { 180 };
    let cards = [[8, 30, 344, card_h]];
    let fy = footer_y(has_images);
    if msg == WM_DRAWITEM && lp.0 != 0 {
        let item = &*(lp.0 as *const DRAWITEMSTRUCT);
        if let Some(image) = item
            .CtlID
            .checked_sub(201)
            .and_then(|i| state.ticket.images.get(i as usize))
        {
            let c = crate::desktop::strip_theme::current().colors();
            aa::rounded(item.hDC, item.rcItem, 0, c.low, c.edge);
            // Keep the original matte behind translucent ticket pixels in either theme.
            let bg_bgr = modal_shell::bgr(0x141922).0;
            if !crate::image_thumbnail::draw::draw(item.hDC, item.rcItem, &image.image, bg_bgr) {
                state.failed.set(true);
                deny();
            }
            return Some(1);
        }
        if item.CtlID == 1 || item.CtlID == 2 {
            let style = if item.CtlID == 1 {
                Style::Primary
            } else {
                Style::Ghost
            };
            modal_shell::controls::draw(item, style, modal_shell::BG_FOOTER);
            return Some(1);
        }
    }
    modal_shell::handle_chrome(hwnd, msg, wp, lp, &cards, Some(fy))
}

pub(super) fn template(
    images: &[crate::live_relay_http::art_prepare::service::confirmation::Preview],
    language: DisplayLanguage,
) -> Vec<u32> {
    fn text(data: &mut Vec<u16>, value: &str) {
        data.extend(value.encode_utf16());
        data.push(0);
    }
    fn word(data: &mut Vec<u16>, value: u32) {
        data.extend([value as u16, (value >> 16) as u16]);
    }
    let mut data = Vec::new();
    word(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    word(&mut data, 0);
    let fy = footer_y(!images.is_empty()) as u16;
    let btn_y = fy + 6;
    data.extend([5 + 2 * images.len() as u16, 0, 0, 360, btn_y + 26, 0, 0]);
    text(
        &mut data,
        ui_text::text_for(language, "integration-art-confirm-title"),
    );
    data.push(9);
    text(&mut data, "Segoe UI");
    let od_btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
    let mut controls = vec![
        (
            modal_shell::TITLE_ID,
            0x82,
            SS_OWNERDRAW.0,
            0,
            0,
            360,
            24,
            "",
        ),
        (
            modal_shell::CLOSE_ID,
            0x80,
            BS_OWNERDRAW as u32,
            336,
            3,
            20,
            18,
            "",
        ),
        (
            101,
            0x81,
            WS_VSCROLL.0
                | WS_TABSTOP.0
                | ES_MULTILINE as u32
                | ES_READONLY as u32
                | ES_AUTOVSCROLL as u32,
            14,
            36,
            332,
            168,
            "",
        ),
        (
            1,
            0x80,
            od_btn,
            206,
            btn_y,
            70,
            20,
            ui_text::text_for(language, "integration-allow-once"),
        ),
        (
            2,
            0x80,
            od_btn,
            282,
            btn_y,
            66,
            20,
            ui_text::text_for(language, "integration-reject"),
        ),
    ];
    for (index, image) in images.iter().enumerate() {
        let x = 14 + index as u16 * 84;
        controls.push((201 + index as u16, 0x82, SS_OWNERDRAW.0, x, 212, 78, 55, ""));
        controls.push((
            301 + index as u16,
            0x82,
            SS_CENTER.0 | 0x80,
            x,
            269,
            78,
            12,
            image.label.as_str(),
        ));
    }
    for (id, class, style, x, y, width, height, label) in controls {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        word(&mut data, WS_CHILD.0 | WS_VISIBLE.0 | style);
        word(&mut data, 0);
        data.extend([x, y, width, height, id, 0xffff, class]);
        text(&mut data, label);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|value| u32::from(value[0]) | u32::from(value[1]) << 16)
        .collect()
}
