//! Grid coordinates belong to the protected preview, never to the source image.
use super::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::{
    Graphics::Gdi::*,
    UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
};
pub(super) const PAGE: usize = 6;
#[derive(Clone, Copy, Default)]
pub(super) struct Sheet {
    pub offset: [usize; 2],
    pub range: Option<[usize; 4]>,
    anchor: Option<[usize; 2]>,
    pub(super) corner: Option<[usize; 2]>,
    invalid: bool,
}
impl Sheet {
    pub fn discard(&mut self) {
        *self = Self {
            invalid: true,
            ..Default::default()
        };
    }
    pub fn start_cell(self) -> Option<[usize; 2]> {
        let [r, c, b, e] = self.range?;
        (self.ready() && b == r + 1 && e == c + 1).then_some([r, c])
    }
    pub fn select_column(&mut self, rows: usize, col: usize) {
        self.range = Some([0, col, rows, col + 1]);
        self.invalid = false;
        self.anchor = None;
        self.corner = None;
    }
    pub fn ready(self) -> bool {
        !self.invalid && self.anchor.is_none() && self.corner.is_none()
    }
    pub fn page(&mut self, size: [usize; 2], axis: usize) {
        self.offset[axis] += PAGE;
        if self.offset[axis] >= size[axis] {
            self.offset[axis] = 0;
        }
        let [r, c] = self.offset;
        self.range = if let Some([y, x]) = self.corner {
            Some([y, x, y + 1, x + 1])
        } else {
            Some([r, c, (r + PAGE).min(size[0]), (c + PAGE).min(size[1])])
        };
        self.anchor = None;
        self.invalid = false;
    }
    fn slots(self, size: [usize; 2], bounds: RECT) -> impl Iterator<Item = ([usize; 2], RECT)> {
        let [r, c] = self.offset;
        let (rows, cols) = ((size[0] - r).min(PAGE), (size[1] - c).min(PAGE));
        let edge = |n, i, l| (i64::from(n) * i as i64 / l as i64) as i32;
        (0..rows).flat_map(move |y| {
            (0..cols).map(move |x| {
                (
                    [r + y, c + x],
                    RECT {
                        left: edge(bounds.right, x, cols),
                        top: edge(bounds.bottom, y, rows),
                        right: edge(bounds.right, x + 1, cols),
                        bottom: edge(bounds.bottom, y + 1, rows),
                    },
                )
            })
        })
    }
    fn gesture(&mut self, msg: u32, point: Option<[usize; 2]>, held: bool) {
        if msg == WM_LBUTTONDOWN {
            self.anchor = point.map(|p| self.corner.unwrap_or(p));
            self.invalid = point.is_none();
            if self.invalid {
                self.corner = None;
                self.range = None;
            }
        }
        let Some([r, c]) = self.anchor else { return };
        if let Some([y, x]) = point.filter(|_| msg != WM_MOUSEMOVE || held) {
            self.range = Some([r.min(y), c.min(x), r.max(y) + 1, c.max(x) + 1]);
            if msg == WM_LBUTTONUP {
                self.anchor = None;
                self.corner = None;
            }
        } else {
            self.anchor = None;
            self.range = None;
            self.invalid = true;
            self.corner = None;
        }
    }
}
pub(super) unsafe fn install(h: HWND, d: &Dialog<'_>) -> Result<()> {
    SetWindowSubclass(
        GetDlgItem(Some(h), 33)?,
        Some(proc),
        1,
        d as *const _ as usize,
    )
    .ok()
}
unsafe fn paint(h: HWND, d: &Dialog<'_>, bounds: RECT, current: bool) {
    use crate::desktop::modal_shell;
    let mut ps = PAINTSTRUCT::default();
    let dc = BeginPaint(h, &mut ps);
    if !dc.is_invalid() {
        let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
        SetDCBrushColor(dc, modal_shell::bgr(0x141922));
        FillRect(dc, &bounds, brush);
        if current {
            if let Block::Table(g) = &d.blocks[d.index.get()] {
                let sheet = d.sheet.get();
                let (rows, cols) = g.size();
                let font = SendMessageW(h, WM_GETFONT, None, None);
                let old = SelectObject(dc, HGDIOBJ(font.0 as *mut _));
                let _ = SetBkMode(dc, TRANSPARENT);
                for ([r, c], rect) in sheet.slots([rows, cols], bounds) {
                    let selected = sheet
                        .range
                        .is_some_and(|[t, l, b, e]| (t..b).contains(&r) && (l..e).contains(&c));
                    let (bg_rgb, border_rgb, fg_rgb) = if selected {
                        (0x2B3620, modal_shell::accent(), modal_shell::accent())
                    } else {
                        (
                            modal_shell::BG_CARD,
                            modal_shell::BORDER_FIELD,
                            modal_shell::text_main(),
                        )
                    };
                    SetDCBrushColor(dc, modal_shell::bgr(bg_rgb));
                    FillRect(dc, &rect, brush);
                    SetDCBrushColor(dc, modal_shell::bgr(border_rgb));
                    FrameRect(dc, &rect, brush);
                    let _ = SetTextColor(dc, modal_shell::bgr(fg_rgb));
                    let mut body = RECT {
                        left: rect.left + 3,
                        right: rect.right - 3,
                        ..rect
                    };
                    let mut label = g
                        .at(r, c)
                        .unwrap()
                        .chars()
                        .take(64)
                        .map(|v| if v.is_control() { ' ' } else { v })
                        .collect::<String>()
                        .encode_utf16()
                        .collect::<Vec<_>>();
                    DrawTextW(
                        dc,
                        &mut label,
                        &mut body,
                        DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
                if !old.is_invalid() {
                    SelectObject(dc, old);
                }
            }
        }
        SetDCBrushColor(dc, modal_shell::bgr(modal_shell::BORDER_FIELD));
        FrameRect(dc, &bounds, brush);
    }
    let _ = EndPaint(h, &ps);
}
unsafe extern "system" fn proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if msg == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(h, Some(proc), id);
        return DefSubclassProc(h, msg, wp, lp);
    }
    if msg == WM_NCHITTEST {
        return LRESULT(HTCLIENT as isize);
    }
    if !matches!(
        msg,
        WM_PAINT | WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSELEAVE
    ) {
        return DefSubclassProc(h, msg, wp, lp);
    }
    let d = &*(data as *const Dialog);
    if msg != WM_PAINT && msg != WM_LBUTTONDOWN && d.sheet.get().anchor.is_none() {
        return LRESULT(0);
    }
    let mut bounds = RECT::default();
    if GetClientRect(h, &mut bounds).is_err() {
        return DefSubclassProc(h, msg, wp, lp);
    }
    let current = (d.current)();
    if msg == WM_PAINT {
        paint(h, d, bounds, current);
    }
    if !current {
        if let Ok(parent) = GetParent(h) {
            d.discard();
            d.error.set(Some(stale()));
            let _ = EndDialog(parent, 0);
        }
        return LRESULT(0);
    }
    if msg == WM_PAINT {
        return LRESULT(0);
    }
    let Block::Table(g) = &d.blocks[d.index.get()] else {
        return LRESULT(0);
    };
    let mut sheet = d.sheet.get();
    let xy = [i32::from(lp.0 as i16), i32::from((lp.0 >> 16) as i16)];
    let (r, c) = g.size();
    let mut point = sheet
        .slots([r, c], bounds)
        .find(|(_, b)| (b.left..b.right).contains(&xy[0]) && (b.top..b.bottom).contains(&xy[1]))
        .map(|(p, _)| p);
    if msg == WM_LBUTTONDOWN {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let mut t = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: h,
            ..Default::default()
        };
        if TrackMouseEvent(&mut t).is_err() {
            point = None;
        }
    }
    sheet.gesture(msg, point.filter(|_| msg != WM_MOUSELEAVE), wp.0 & 1 != 0);
    d.sheet.set(sheet);
    let _ = InvalidateRect(Some(h), None, false);
    if let Ok(parent) = GetParent(h) {
        if let Err(e) = layout::status(parent, d) {
            d.error.set(Some(e));
            let _ = EndDialog(parent, 0);
        }
    }
    LRESULT(0)
}
