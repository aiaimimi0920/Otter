//! Paint an immutable grid snapshot. Invalid monitor pixels are visibly distinct from sampled black.
use super::*;
use crate::capture_loupe_layout::scale;
use crate::desktop::{modal_shell::bgr, strip_theme, tool_panel::font};
use neuro_mini_ui::theme::Graphite;
pub(super) struct Picture {
    pub window: Cell<HWND>,
    pub grid: Cell<Grid>,
    pub format: Cell<Format>,
    pub boolean_tab: Cell<bool>,
    pub base: Cell<Option<[u8; 3]>>,
    pub pending: Cell<Option<u64>>,
    pub placement: Cell<Option<(Bounds, POINT, Option<Bounds>)>>,
    pub placed: Cell<Option<Bounds>>,
    pub(super) samples: Arc<super::sampler::Shared>,
}

impl Picture {
    pub(super) fn new(samples: Arc<super::sampler::Shared>) -> Self {
        Self {
            window: Cell::default(),
            grid: Cell::new([None; 225]),
            format: Cell::default(),
            boolean_tab: Cell::default(),
            base: Cell::default(),
            pending: Cell::default(),
            placement: Cell::default(),
            placed: Cell::default(),
            samples,
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[test]
fn loupe_gdi_grid_preserves_center_color_and_draws_contrasting_edges() {
    unsafe {
        let owner = Window(
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                20,
                20,
                None,
                None,
                None,
                None,
            )
            .unwrap(),
        );
        let hud = Hud::new(owner.0).unwrap();
        let hwnd = hud.ensure_window().unwrap();
        let dpi = GetDpiForWindow(hwnd);
        let s = |v| scale(v, dpi);
        let dib = crate::software_dib::Bitmap::new(
            windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
                width: s(168) as u32,
                height: s(204) as u32,
            },
        )
        .unwrap();
        for (theme, rgb, ink) in [
            (Graphite::Light, [250, 250, 250], 0),
            (Graphite::Dark, [1, 2, 3], 0xffffff),
        ] {
            let mut grid = [None; 225];
            grid[112] = Some(rgb);
            hud.picture.grid.set(grid);
            render(dib.dc(), hwnd, &hud.picture, theme);
            GdiFlush().ok().unwrap();
            let at = |x, y| GetPixel(dib.dc(), s(x), s(y)).0;
            assert_eq!(at(0, 0), bgr(theme.colors().edge).0);
            assert_eq!(at(4, 4), bgr(theme.colors().panel).0);
            assert_eq!(at(84, 68), u32::from_le_bytes([rgb[0], rgb[1], rgb[2], 0]));
            assert_eq!(at(80, 68), ink);
            assert_eq!(at(79, 68), ink ^ 0xffffff);
            assert_ne!(at(26, 10), at(34, 10));
        }
        drop(owner);
        assert!(hud.hwnd().is_invalid());
    }
}
const ID: usize = 0x434c50;
pub(super) unsafe fn attach(hwnd: HWND, picture: Rc<Picture>) -> Result<()> {
    let ptr = Rc::into_raw(picture);
    if !SetWindowSubclass(hwnd, Some(procedure), ID, ptr as usize).as_bool() {
        drop(Rc::from_raw(ptr));
        return Err(Error::from_win32());
    }
    // A single HWND-owned Microsoft YaHei UI font, not a GDI allocation per sample.
    font::update(hwnd, GetDpiForWindow(hwnd))
}
unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_DPICHANGED => {
            if let Err(error) = font::update(hwnd, (wp.0 & 0xffff) as u32) {
                eprintln!("native-picker-font: {error}");
            }
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        super::sampler::READY => {
            let picture = &*(data as *const Picture);
            picture.receive(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            if !dc.is_invalid() {
                let picture = &*(data as *const Picture);
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                if let Ok(Some(frame)) = crate::desktop::buffered_paint::Frame::begin(dc, &client) {
                    render(frame.dc, hwnd, picture, strip_theme::current());
                    let _ = frame.commit();
                } else {
                    render(dc, hwnd, picture, strip_theme::current());
                }
            }
            let _ = EndPaint(hwnd, &ps);
            LRESULT(0)
        }
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_NCDESTROY => {
            font::release(hwnd);
            let _ = RemoveWindowSubclass(hwnd, Some(procedure), ID);
            Rc::from_raw(data as *const Picture)
                .window
                .set(HWND::default());
            DefSubclassProc(hwnd, msg, wp, lp)
        }
        _ => DefSubclassProc(hwnd, msg, wp, lp),
    }
}
unsafe fn render(dc: HDC, hwnd: HWND, p: &Picture, theme: Graphite) {
    let dpi = GetDpiForWindow(hwnd);
    let s = |v| scale(v, dpi);
    let brush = HBRUSH(GetStockObject(DC_BRUSH).0);
    let area = |l, t, r, b| RECT {
        left: s(l),
        top: s(t),
        right: s(r),
        bottom: s(b),
    };
    let fill = |rect: RECT, rgb: u32| {
        SetDCBrushColor(dc, COLORREF(rgb));
        FillRect(dc, &rect, brush);
    };
    let grid = p.grid.get();
    let colors = theme.colors();
    let bounds = area(0, 0, 168, p.height());
    fill(bounds, bgr(colors.panel).0);
    SetDCBrushColor(dc, bgr(colors.edge));
    FrameRect(dc, &bounds, brush);
    for (i, c) in grid.iter().enumerate() {
        let x = (i % 15) as i32;
        let y = (i / 15) as i32;
        let rgb = c.map_or(
            bgr(if (x + y) % 2 == 0 {
                colors.edge
            } else {
                colors.control
            })
            .0,
            |[r, g, b]| u32::from_le_bytes([r, g, b, 0]),
        );
        fill(area(24 + x * 8, 8 + y * 8, 32 + x * 8, 16 + y * 8), rgb);
    }
    let center = grid[112];
    let ink = if center.is_some_and(crate::color_format::use_black_cross) {
        0
    } else {
        0xffffff
    };
    // Double outline leaves the center pixel itself visible.
    for (inset, color) in [(-1, ink ^ 0xffffff), (0, ink)] {
        SetDCBrushColor(dc, COLORREF(color));
        FrameRect(
            dc,
            &area(80 + inset, 64 + inset, 88 - inset, 72 - inset),
            brush,
        );
    }
    let old_font = SelectObject(dc, font::object(hwnd));
    SetBkMode(dc, TRANSPARENT);
    let format = p.format.get();
    let header = match format {
        Format::Hex => "capture-loupe-hex",
        Format::Rgb => "capture-loupe-rgb",
        Format::Hsl => "capture-loupe-hsl",
    };
    for (y, text) in [
        (131, crate::ui_text::text(header).to_string()),
        (
            156,
            center.map_or_else(|| "—".into(), |c| format.describe(c)),
        ),
        (
            181,
            crate::ui_text::text(if p.base.get().is_some() {
                "capture-loupe-wcag-keys"
            } else if p.boolean_tab.get() {
                "capture-loupe-boolean-keys"
            } else {
                "capture-loupe-keys"
            })
            .into(),
        ),
    ] {
        SetTextColor(dc, bgr(if y == 181 { colors.muted } else { colors.text }));
        let mut units: Vec<_> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut units,
            &mut area(1, y, 167, y + 22),
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }
    if let Some(base) = p.base.get() {
        super::wcag_paint::render(dc, dpi, base, center, theme);
    }
    SelectObject(dc, old_font);
}
