//! The active tab is independent of keyboard focus. Cache only small, built-in SVG glyphs;
//! if a glyph cannot be prepared, let the original property painter draw the control.
use crate::desktop::{modal_shell::aa, pin_settings::*, strip_theme};
use neuro_mini_ui::theme::Graphite;
use resvg::{tiny_skia, usvg};
use std::cell::RefCell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::Win32::Graphics::Gdi::{
    StretchDIBits, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{GetPropW, RemovePropW, SetPropW};

const SELECTED: PCWSTR = w!("Otter.PinSettings.Selected");
const FILL: u32 = 0x232d21;
const INK: u32 = 0xd9ff38;

pub(in crate::desktop) fn active_face() -> (u32, u32, u32) {
    (
        FILL,
        INK,
        match strip_theme::current() {
            Graphite::Dark => INK,
            Graphite::Light => FILL,
        },
    )
}

const ACTIONS: [u16; 10] = [
    FLIP_X,
    FLIP_Y,
    BORDER,
    PIXEL_CRISP,
    PIXEL_GRID,
    202,
    203,
    205,
    206,
    212,
];

fn bit(field: u16) -> usize {
    ACTIONS
        .iter()
        .position(|id| *id == field)
        .map_or(0, |i| 1 << i)
}

pub(in crate::desktop) unsafe fn publish(
    viewport: HWND,
    fields: impl Iterator<Item = u16>,
) -> Result<()> {
    let mask = fields.fold(0, |v, id| v | bit(id));
    if mask != GetPropW(viewport, SELECTED).0 as usize {
        if mask == 0 {
            clear(viewport);
        } else {
            SetPropW(viewport, SELECTED, Some(HANDLE(mask as *mut _)))?;
        }
    }
    Ok(())
}

pub(in crate::desktop) unsafe fn clear(viewport: HWND) {
    let _ = RemovePropW(viewport, SELECTED);
}

fn source(id: u16, receive: bool) -> Option<&'static str> {
    macro_rules! svg {
        ($name:literal) => {
            include_str!(concat!("../../assets/edit-strip/Settings", $name, ".svg"))
        };
    }
    Some(match id {
        TAB_SETTINGS => svg!(""),
        TAB_LAYERS => svg!("Layers"),
        TAB_NODE => svg!("Node"),
        FLIP_X => svg!("FlipX"),
        FLIP_Y => svg!("FlipY"),
        BORDER => svg!("Border"),
        PIXEL_CRISP => svg!("PixelCrisp"),
        PIXEL_GRID => svg!("PixelGrid"),
        202 => svg!("Send"),
        203 => svg!("Receive"),
        205 if receive => svg!("OneWayReceive"),
        205 => svg!("OneWay"),
        206 => svg!("TwoWay"),
        212 => svg!("Snapshot"),
        _ => return None,
    })
}

struct Glyph {
    source: &'static str,
    size: i32,
    pixels: Vec<u8>,
}

impl Glyph {
    fn new(source: &'static str, size: i32) -> Option<Self> {
        let mut xml = source.replace("currentColor", &format!("#{INK:06x}"));
        if !source.contains("xmlns=") {
            xml = xml.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1);
        }
        let tree = usvg::Tree::from_str(&xml, &usvg::Options::default()).ok()?;
        let mut bitmap = tiny_skia::Pixmap::new(size as u32, size as u32)?;
        bitmap.fill(tiny_skia::Color::from_rgba8(0x23, 0x2d, 0x21, 255));
        let s = size as f32 / tree.size().width();
        resvg::render_checked(
            &tree,
            tiny_skia::Transform::from_scale(s, s),
            &mut bitmap.as_mut(),
        )
        .ok()?;
        let mut pixels = bitmap.take();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Some(Self {
            source,
            size,
            pixels,
        })
    }
}

thread_local! { static GLYPHS: RefCell<Vec<Glyph>> = const { RefCell::new(Vec::new()) }; }

pub(super) unsafe fn paint(viewport: HWND, item: &DRAWITEMSTRUCT, id: u16, tab: u16) -> bool {
    if id != tab && bit(id) & GetPropW(viewport, SELECTED).0 as usize == 0 {
        return false;
    }
    let receive = frame::status_mask(viewport) & frame::RECEIVE_MODE != 0;
    let Some(svg) = source(id, receive) else {
        return false;
    };
    let r = item.rcItem;
    let dpi = GetDpiForWindow(viewport).clamp(96, 576) as i32;
    let size = (18 * dpi + 48) / 96;
    if r.right - r.left < size || r.bottom - r.top < size {
        return false;
    }
    GLYPHS.with(|cache| {
        let mut entries = cache.borrow_mut();
        let glyph = if let Some(g) = entries.iter().find(|g| g.size == size && g.source == svg) {
            g
        } else {
            let Some(g) = Glyph::new(svg, size) else {
                return false;
            };
            if entries.len() == 16 {
                entries.remove(0);
            }
            entries.push(g);
            entries.last().unwrap()
        };
        let (fill, ink, edge) = active_face();
        let focus = item.itemState.0 & (ODS_FOCUS.0 | ODS_SELECTED.0) != 0;
        let panel = if (205..=206).contains(&id) || id == 212 {
            strip_theme::current().colors().low
        } else {
            strip_theme::current().colors().panel
        };
        aa::fill(item.hDC, r, panel);
        aa::rounded(
            item.hDC,
            r,
            (5 * dpi + 48) / 96,
            fill,
            if focus { ink } else { edge },
        );
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        StretchDIBits(
            item.hDC,
            (r.right + r.left - size) / 2,
            (r.bottom + r.top - size) / 2,
            size,
            size,
            0,
            0,
            size,
            size,
            Some(glyph.pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) > 0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_settings_selected_glyphs_keep_graphite_ink_at_both_scales() {
        for id in ACTIONS
            .into_iter()
            .chain([TAB_SETTINGS, TAB_LAYERS, TAB_NODE])
        {
            for size in [18, 27] {
                for receive in [false, true] {
                    let g = Glyph::new(source(id, receive).unwrap(), size)
                        .unwrap_or_else(|| panic!("field {id}, {size}, receive {receive}"));
                    assert!(
                        g.pixels.chunks_exact(4).any(|p| p[1] > 190),
                        "field {id}, {size}"
                    );
                    assert_eq!(&g.pixels[0..3], &[0x21, 0x2d, 0x23]);
                }
            }
        }
        assert_ne!(source(205, true), source(205, false));
    }
}
