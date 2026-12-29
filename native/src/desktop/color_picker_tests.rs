//! Geometry and native render/input regressions for both common Windows scales.
use super::*;
use crate::desktop::{
    color_dialog::ON_OPEN, modal_bitmap_fixture,
    workspace_window_fixture::with_private_input_desktop,
};
use layout::{px, rect};
use neuro_mini_ui::{
    form::Form,
    theme::{Density, Graphite},
};

fn sample(index: u8) -> Rgba {
    Rgba {
        r: 40 + index,
        g: 80,
        b: 140,
        a: if index == 0 { 0 } else { 255 },
    }
}

fn fixture(dpi: u32, theme: Graphite) -> (Layout, Options, Form) {
    let y = if theme == Graphite::Dark { 40 } else { 1010 };
    let lay = Layout::anchored(
        rect(120, y, 20, 20),
        rect(0, 0, 1920, 1080),
        dpi,
        true,
        true,
    );
    let options = Options {
        palette: (0..24).map(sample).collect(),
        initial: Rgba {
            r: 64,
            g: 128,
            b: 128,
            a: 128,
        },
        allow_alpha: true,
        screen_pick: true,
    };
    let form = Form::new(theme, Density::Normal, dpi).unwrap();
    (lay, options, form)
}

unsafe fn open(dpi: u32, theme: Graphite, observe: fn(HWND)) -> ColorResult {
    let (lay, options, form) = fixture(dpi, theme);
    ON_OPEN.set(Some(observe));
    let result = track_at(HWND::default(), lay, options, Some(form)).unwrap();
    assert!(ON_OPEN.take().is_none());
    result
}

#[test]
fn color_picker_rail_hit_bands_cover_thumbs_without_overlap() {
    for dpi in [96, 144] {
        for alpha in [false, true] {
            for pick in [false, true] {
                let lay = Layout::anchored(
                    rect(120, 40, 20, 20),
                    rect(0, 0, 1920, 1080),
                    dpi,
                    alpha,
                    pick,
                );
                for (i, bar) in [Some(lay.hue_bar()), lay.alpha_bar()]
                    .into_iter()
                    .enumerate()
                {
                    let Some(r) = bar else { continue };
                    for x in [r.left - 5, r.left, r.right + 5] {
                        let hit = |y| lay.drag_at(POINT { x, y: dip(y, dpi) }) == Some(1 + i as u8);
                        let height = (0..px(280, dpi)).filter(|y| hit(*y)).count();
                        assert!(
                            height >= px(14, dpi) as usize,
                            "{dpi} dpi rail {i}: {height}"
                        );
                        assert!(hit(px(r.top - 2, dpi)) && hit(px(r.bottom + 2, dpi)));
                    }
                }
            }
        }
    }
}

fn post_key(hwnd: HWND, key: VIRTUAL_KEY) {
    unsafe { PostMessageW(Some(hwnd), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(0)).unwrap() };
}

unsafe fn check_pixels(d: &Data, bounds: RECT, pixel: impl Fn(i32, i32) -> u32) -> Vec<[u8; 4]> {
    let lay = d.layout;
    let dpi = lay.dpi;
    let theme = d.theme().unwrap();
    let panel = theme.colors().panel;
    for (part, r) in [
        ("SV", lay.sv()),
        ("hue", lay.hue_bar()),
        ("alpha", lay.alpha_bar().unwrap()),
    ] {
        let r = lay.to_px(r);
        for x in [r.left, r.right - 1] {
            for y in [r.top, r.bottom - 1] {
                assert_eq!(
                    pixel(x, y),
                    panel,
                    "{theme:?} {dpi} {part} leaked at {x},{y}"
                );
            }
        }
        let mid = (r.top + r.bottom) / 2;
        assert_ne!(
            pixel(r.left + px(6, dpi), mid),
            pixel(r.right - px(6, dpi), mid),
            "missing {part} gradient"
        );
    }
    let swatch = lay.to_px(lay.swatch(0, 0));
    let mut red = 0;
    for y in lay.to_px(lay.palette_area()).top..swatch.bottom {
        for x in swatch.left..swatch.right {
            let [_, r, g, b] = pixel(x, y).to_be_bytes();
            if i32::from(r) - i32::from(g.max(b)) > 30 {
                let pad = px(2, dpi);
                assert!((swatch.top + pad..swatch.bottom - pad).contains(&y));
                assert!((swatch.left + pad..swatch.right - pad).contains(&x));
                red += 1;
            }
        }
    }
    assert!(red > 10, "missing transparency slash");
    let apply = lay.to_px(lay.apply_btn());
    assert_eq!(
        pixel(apply.left + px(10, dpi), (apply.top + apply.bottom) / 2),
        0xd9ff38
    );

    // WM_PRINT includes the real child HWNDs, but not the independently
    // composed transparent frame. Check the actual ULW source, too.
    let frame = paint::frame::bitmap(d, &d.chrome()).unwrap();
    GdiFlush().ok().unwrap();
    let pixels = frame.pixels();
    let top = px(lay.body_top(), dpi);
    let bottom = top + bounds.bottom - px(layout::TIP_HEIGHT, dpi);
    let alpha = |x: i32, y: i32| pixels[(y * bounds.right + x) as usize][3];
    for (x, dx) in [(0, 1), (bounds.right - 1, -1)] {
        for (y, dy) in [(top, 1), (bottom - 1, -1)] {
            assert_eq!(alpha(x, y), 0, "{theme:?} {dpi} opaque corner");
            assert!(
                (0..px(9, dpi)).any(|i| (1..255).contains(&alpha(x + dx * i, y + dy))),
                "aliased corner at {x},{y}"
            );
        }
    }
    let mid = bounds.right / 2;
    assert_eq!(alpha(mid, top), 255);
    assert_eq!(alpha(mid, top + px(3, dpi)), 0);
    let tip_y = if lay.above { bottom + 1 } else { top - 2 };
    assert_eq!(alpha(lay.pointer_x, tip_y), 255);
    pixels
}

#[test]
fn color_picker_offscreen_pixels_cover_gradients_slash_apply_and_alpha_frame() {
    use crate::software_dib::Bitmap;
    use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;

    // Use the popup's real software renderer, but supply focus and hover explicitly:
    // no HWND, desktop, cursor or keyboard state is needed to reproduce the pixels.
    for theme in [Graphite::Dark, Graphite::Light] {
        for dpi in [96, 144] {
            let (lay, options, form) = fixture(dpi, theme);
            let bounds = lay.to_px(rect(0, 0, layout::WIDTH, layout::TOTAL_HEIGHT));
            let dib = Bitmap::new(D2D_SIZE_U {
                width: bounds.right as u32,
                height: bounds.bottom as u32,
            })
            .unwrap();
            unsafe {
                let d = picker_data(HWND::default(), lay, options, Some(form)).unwrap();
                paint::shell_with_focus(&d, dib.dc(), controls::ID_HEX).unwrap();
                for (id, area) in [
                    (controls::ID_PALETTE, lay.palette_area()),
                    (controls::ID_APPLY, lay.apply_btn()),
                ] {
                    let item = DRAWITEMSTRUCT {
                        CtlID: id as u32,
                        hDC: dib.dc(),
                        rcItem: lay.to_px(area),
                        ..Default::default()
                    };
                    paint::controls_paint::control_with_hover(&d, &item, false).unwrap();
                }
                GdiFlush().ok().unwrap();
                let bgra = dib.pixels();
                let pixel = |x: i32, y: i32| {
                    let [b, g, r, _] = bgra[(y * bounds.right + x) as usize];
                    u32::from_be_bytes([0, r, g, b])
                };
                check_pixels(&d, bounds, pixel);
                // Permit font antialiasing but require dark text inside the bright button.
                let apply = lay.to_px(lay.apply_btn());
                let pad = px(5, dpi);
                assert!(
                    (apply.top + pad..apply.bottom - pad).any(|y| {
                        (apply.left + pad..apply.right - pad).any(|x| {
                            let [_, r, g, b] = pixel(x, y).to_be_bytes();
                            r.max(g).max(b) < 64
                        })
                    }),
                    "{theme:?} {dpi}: missing dark Apply label"
                );
            }
        }
    }
}

fn sample_pixels(hwnd: HWND) {
    unsafe {
        let d = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Data);
        let (bounds, rgb) = modal_bitmap_fixture::client_rgb(hwnd);
        let pixels = check_pixels(d, bounds, |x, y| {
            let at = ((y * bounds.right + x) * 3) as usize;
            u32::from_be_bytes([0, rgb[at], rgb[at + 1], rgb[at + 2]])
        });
        if let Some(dir) = std::env::var_os("OTTER_TEST_EXPORT_LAYOUT_DIR") {
            let lay = d.layout;
            let dpi = lay.dpi;
            let theme = d.theme().unwrap();
            let panel = theme.colors().panel;
            let top = px(lay.body_top(), dpi);
            let bottom = top + bounds.bottom - px(layout::TIP_HEIGHT, dpi);
            let mut image = rgb;
            for (i, [blue, green, red, a]) in pixels.into_iter().enumerate() {
                let x = i as i32 % bounds.right;
                let y = i as i32 / bounds.right;
                let pad = px(3, dpi);
                if x < pad || x >= bounds.right - pad || y < top + pad || y >= bottom - pad {
                    let matte = (255 - a) / 2;
                    image[i * 3..i * 3 + 3].copy_from_slice(&[
                        red + matte,
                        green + matte,
                        blue + matte,
                    ]);
                }
            }
            modal_bitmap_fixture::save(
                &dir,
                &format!("color-picker-{theme:?}-{dpi}"),
                panel,
                bounds,
                &image,
            );
        }
        post_key(hwnd, VK_ESCAPE);
    }
}

#[test]
fn color_picker_pixels_keep_rounded_rails_slash_and_alpha_frame_in_both_themes() {
    with_private_input_desktop(|| unsafe {
        for theme in [Graphite::Dark, Graphite::Light] {
            for dpi in [96, 144] {
                assert_eq!(open(dpi, theme, sample_pixels).action, ColorAction::Cancel);
            }
        }
    });
}

fn navigate(hwnd: HWND) {
    unsafe {
        let d = &*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Data);
        let lay = d.layout;
        let grid = child(hwnd, controls::ID_PALETTE);
        let swatch = lay.swatch(1, 0);
        let del = lay.swatch_remove(swatch);
        assert!(del.top > swatch.top && del.right < swatch.right);
        let center = |r: RECT| POINT {
            x: (r.left + r.right) / 2,
            y: (r.top + r.bottom) / 2,
        };
        let mut pt = center(lay.to_px(del));
        ClientToScreen(hwnd, &mut pt).ok().unwrap();
        palette::hover(hwnd, d, Some(pt));
        assert_eq!(d.hot_swatch.get(), Some(1));
        assert!(d.hot_remove.get());
        palette::click(hwnd, d, center(del), false);
        assert_eq!(*d.removed.borrow(), [sample(1)]);
        assert_eq!(GetFocus(), grid);
        // A second click on the newly exposed color cannot delete an invisible badge.
        palette::click(hwnd, d, center(del), false);
        assert_eq!(d.value.get().rgba(true), sample(2));
        assert_eq!(d.palette.borrow().len(), 23);
        for key in [VK_DELETE, VK_DELETE, VK_HOME, VK_DELETE, VK_END] {
            assert!(palette::key(hwnd, d, key));
        }
        assert_eq!(*d.removed.borrow(), [sample(1), sample(2)]);
        assert_eq!(d.selected.get(), Some(22));
        assert_eq!(d.scroll.get(), Layout::max_scroll(22));
        assert!(palette::key(hwnd, d, VK_SPACE));
        assert_eq!(
            d.selected.get(),
            Some(0),
            "duplicate Add finds the transparent cell"
        );
        assert_eq!(d.palette.borrow().len(), 22);
        assert!(palette::key(hwnd, d, VK_END));
        assert!(palette::key(hwnd, d, VK_RIGHT));
        assert_eq!(d.selected.get(), Some(0));
        assert_eq!(d.scroll.get(), 0);

        // Exercise the modal pump, not just the navigation function. Starting
        // in column 2, cross both row boundaries and return to column 2, row 1.
        let mut click = center(lay.to_px(lay.swatch(2, 0)));
        ClientToScreen(hwnd, &mut click).ok().unwrap();
        ScreenToClient(grid, &mut click).ok().unwrap();
        PostMessageW(
            Some(grid),
            WM_LBUTTONDOWN,
            WPARAM(0),
            LPARAM(((click.y << 16) | click.x) as isize),
        )
        .unwrap();
        for key in [VK_RIGHT, VK_DOWN, VK_DOWN, VK_LEFT, VK_UP, VK_RETURN] {
            post_key(grid, key);
        }
        post_key(hwnd, VK_ESCAPE);
    }
}

#[test]
fn color_picker_palette_click_and_keys_navigate_scroll_and_remove_once() {
    for dpi in [96, 144] {
        with_private_input_desktop(move || unsafe {
            let result = open(dpi, Graphite::Dark, navigate);
            assert_eq!(result.action, ColorAction::Apply(sample(12)));
            assert_eq!(result.removed, [sample(1), sample(2)]);
            assert_eq!(result.palette.len(), 22);
            assert_eq!(result.palette[0], sample(0));
        });
    }
}
