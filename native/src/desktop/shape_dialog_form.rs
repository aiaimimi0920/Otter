//! Compact, editable Graphite forms for group names and explicit legacy coordinates.
use super::modal_shell::{self, aa, px};
use crate::ui_text::text;
use neuro_mini_ui::theme::Feedback;
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{InvalidateRect, MapWindowPoints, HDC};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    GetDlgItem, GetWindowRect, IsWindowVisible, SetDlgItemTextW, BS_OWNERDRAW, DS_MODALFRAME,
    DS_SETFONT, ES_AUTOHSCROLL, IDCANCEL, IDOK, WM_CTLCOLORSTATIC, WM_ERASEBKGND, WS_BORDER,
    WS_CHILD, WS_CLIPCHILDREN, WS_POPUP, WS_TABSTOP, WS_VISIBLE,
};
#[cfg(test)]
use windows::Win32::UI::WindowsAndMessaging::{GetDlgItemTextW, IsDialogMessageW, MSG, WM_KEYDOWN};

type Item<'a> = (u16, u16, u32, u16, u16, u16, u16, &'a str);

pub(super) fn encode(title: &str, width: u16, height: u16, items: &[Item<'_>]) -> Vec<u32> {
    let mut data = Vec::<u16>::new();
    let string = |d: &mut Vec<u16>, t: &str| d.extend(t.encode_utf16().chain([0]));
    let dword = |d: &mut Vec<u16>, v: u32| d.extend([v as u16, (v >> 16) as u16]);
    dword(
        &mut data,
        WS_POPUP.0 | WS_CLIPCHILDREN.0 | DS_MODALFRAME as u32 | DS_SETFONT as u32,
    );
    dword(&mut data, 0);
    data.extend([items.len() as u16, 0, 0, width, height, 0, 0]);
    string(&mut data, title);
    data.push(9);
    string(&mut data, "Microsoft YaHei UI");
    for &(id, class, style, x, y, w, h, label) in items {
        if data.len() % 2 != 0 {
            data.push(0);
        }
        dword(&mut data, WS_CHILD.0 | WS_VISIBLE.0 | style);
        dword(&mut data, 0);
        data.extend([x, y, w, h, id, 0xffff, class]);
        string(&mut data, label);
        data.push(0);
    }
    if data.len() % 2 != 0 {
        data.push(0);
    }
    data.chunks_exact(2)
        .map(|words| words[0] as u32 | ((words[1] as u32) << 16))
        .collect()
}

#[derive(Clone, Copy)]
pub(in crate::desktop) enum Form {
    Group,
    Legacy,
}

impl Form {
    fn footer(self) -> u16 {
        match self {
            Self::Group => 82,
            Self::Legacy => 96,
        }
    }

    fn status(self) -> i32 {
        match self {
            Self::Group => super::ERROR,
            Self::Legacy => 104,
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Group => "",
            Self::Legacy => text("session-coordinates-help"),
        }
    }

    pub(in crate::desktop) fn template(self) -> Vec<u32> {
        let title = match self {
            Self::Group => text("shape-group-title"),
            Self::Legacy => text("session-coordinates-title"),
        };
        let fy = self.footer();
        let btn = WS_TABSTOP.0 | BS_OWNERDRAW as u32;
        let edit = WS_BORDER.0 | WS_TABSTOP.0 | ES_AUTOHSCROLL as u32;
        // Keep opaque STATIC backgrounds off the parent's outer frame, header rule and card edge.
        let mut items = vec![(modal_shell::TITLE_ID, 0x82, 0x000D, 1, 1, 243, 22, title)];
        match self {
            Self::Group => items.push((super::INPUT as u16, 0x81, edit, 14, 35, 242, 18, "")),
            Self::Legacy => {
                for (i, label) in ["session-origin-x", "session-origin-y", "session-scale"]
                    .into_iter()
                    .enumerate()
                {
                    let x = 14 + 83 * i as u16;
                    items.push((201 + i as u16, 0x82, 0, x, 35, 76, 11, text(label)));
                    items.push((101 + i as u16, 0x81, edit, x, 49, 76, 18, ""));
                }
            }
        }
        // First tab stop must be the draft, not the header close button.
        items.extend([
            (
                self.status() as u16,
                0x82,
                0,
                14,
                fy - 24,
                242,
                19,
                self.help(),
            ),
            (
                IDCANCEL.0 as u16,
                0x80,
                btn,
                158,
                fy + 6,
                46,
                18,
                text("common-cancel"),
            ),
            (
                IDOK.0 as u16,
                0x80,
                btn,
                210,
                fy + 6,
                46,
                18,
                text("common-ok"),
            ),
            (modal_shell::CLOSE_ID, 0x80, btn, 244, 4, 20, 16, ""),
        ]);
        encode(title, 270, fy + 30, &items)
    }

    pub(in crate::desktop) unsafe fn feedback(self, h: HWND, invalid: &[bool], submit: bool) {
        let first = invalid.iter().position(|&bad| bad);
        let label = match (first, self) {
            (None, _) => self.help(),
            (Some(_), Self::Group) => text("shape-name-invalid"),
            (Some(_), Self::Legacy) => text("session-coordinates-invalid"),
        };
        let _ = SetDlgItemTextW(h, self.status(), &HSTRING::from(label));
        let _ = InvalidateRect(Some(h), None, true);
        // Editing one bad field must not move the caret to another one.
        if submit && IsWindowVisible(h).as_bool() {
            if let Some(edit) =
                first.and_then(|i| GetDlgItem(Some(h), super::INPUT + i as i32).ok())
            {
                let _ = SetFocus(Some(edit));
            }
        }
    }

    pub(in crate::desktop) unsafe fn chrome(
        self,
        h: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        invalid: &[bool],
    ) -> Option<isize> {
        let fy = i32::from(self.footer());
        let handled =
            modal_shell::handle_chrome(h, msg, wp, lp, &[[6, 28, 258, fy - 32]], Some(fy))?;
        if msg == WM_CTLCOLORSTATIC && invalid.contains(&true) {
            modal_shell::controls::danger_label(h, wp, lp, self.status());
        }
        if msg == WM_ERASEBKGND {
            for (i, &bad) in invalid.iter().enumerate() {
                if bad {
                    invalid_ring(h, HDC(wp.0 as _), super::INPUT + i as i32);
                }
            }
        }
        Some(handled)
    }
}

/// The parent owns only the outer error ring; the EDIT keeps its focus frame, IME and selection.
unsafe fn invalid_ring(h: HWND, dc: HDC, id: i32) {
    let Ok(edit) = GetDlgItem(Some(h), id) else {
        return;
    };
    let mut rect = RECT::default();
    if GetWindowRect(edit, &mut rect).is_err() {
        return;
    }
    let mut corners = [
        POINT {
            x: rect.left,
            y: rect.top,
        },
        POINT {
            x: rect.right,
            y: rect.bottom,
        },
    ];
    let _ = MapWindowPoints(None, Some(h), &mut corners);
    let bounds = RECT {
        left: corners[0].x,
        top: corners[0].y,
        right: corners[1].x,
        bottom: corners[1].y,
    };
    let panel = crate::desktop::strip_theme::current().colors().panel;
    aa::rounded(
        dc,
        aa::inset(bounds, -px(h, 3)),
        px(h, 8),
        panel,
        Feedback::Danger.mark(),
    );
}

#[cfg(test)]
pub(in crate::desktop) mod fixture {
    use super::*;

    pub(in crate::desktop) unsafe fn read(h: HWND, id: i32) -> String {
        let mut buf = [0u16; 512];
        let n = GetDlgItemTextW(h, id, &mut buf) as usize;
        String::from_utf16(&buf[..n]).unwrap()
    }

    pub(in crate::desktop) unsafe fn press(h: HWND, edit: HWND, key: usize) {
        assert!(IsDialogMessageW(
            h,
            &MSG {
                hwnd: edit,
                message: WM_KEYDOWN,
                wParam: WPARAM(key),
                ..Default::default()
            }
        )
        .as_bool());
    }

    pub(in crate::desktop) unsafe fn assert_ring(h: HWND, edit: HWND, expected: bool) {
        let (bounds, rgb) = crate::desktop::modal_bitmap_fixture::client_rgb(h);
        let mut r = RECT::default();
        GetWindowRect(edit, &mut r).unwrap();
        let p = px(h, 3);
        let x = (r.left + r.right) / 2;
        let y = (r.top + r.bottom) / 2;
        // Sampling only the top misses children shifted down and right by a nonclient inset.
        let mut edges = [
            POINT { x, y: r.top - p },
            POINT {
                x,
                y: r.bottom + p - 1,
            },
            POINT { x: r.left - p, y },
            POINT {
                x: r.right + p - 1,
                y,
            },
        ];
        let _ = MapWindowPoints(None, Some(h), &mut edges);
        for POINT { x, y } in edges {
            let index = (y * bounds.right + x) as usize * 3;
            assert_eq!(
                rgb[index..index + 3] == Feedback::Danger.mark().to_be_bytes()[1..],
                expected,
                "error ring at ({x},{y})"
            );
        }
    }
}
