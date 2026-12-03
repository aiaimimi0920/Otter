//! One trusted glyph source for the compact toolbar and buffered popup rows.
pub(super) fn source(index: usize) -> &'static str {
    match index {
        0 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 17 17 3M5 10 8 13M10 5 13 8"/><path d="M17 19 20 22 23 19Z" fill="currentColor" stroke="none"/></svg>"#
        }
        1 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M6 3 3 17H18M5 10C9 10 11 12 11 17"/><path d="M17 19 20 22 23 19Z" fill="currentColor" stroke="none"/></svg>"#
        }
        2 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M2 10C7 3 13 3 18 10C13 17 7 17 2 10Z"/><circle cx="10" cy="10" r="3"/><path d="M17 19 20 22 23 19Z" fill="currentColor" stroke="none"/></svg>"#
        }
        3 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M2 10C7 3 13 3 18 10C13 17 7 17 2 10ZM3 18 18 2"/><path d="M17 19 20 22 23 19Z" fill="currentColor" stroke="none"/></svg>"#
        }
        4 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="2" y="2" width="16" height="15" rx="2"/><path d="M3 14 7 9 11 13M10 6 13 9 18 3"/><path d="M17 19 20 22 23 19Z" fill="currentColor" stroke="none"/></svg>"#
        }
        5 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect x="3" y="3" width="18" height="18" rx="3"/><path d="M10 9 12 7V17M9 17H15"/></svg>"#
        }
        _ => unreachable!("closed ruler glyph set"),
    }
}
pub(super) fn button(index: usize) -> neuro_mini_ui::Icon {
    neuro_mini_ui::Icon::svg(source(index))
}
pub(super) fn thumbnail(index: usize) -> windows::core::Result<crate::image_thumbnail::Thumbnail> {
    use resvg::{tiny_skia, usvg};
    use windows::{core::Error, Win32::Foundation::E_FAIL};
    // Only the fixed in-process glyphs above reach this renderer: no fonts,
    // external references, user SVG, or image I/O.
    let xml = source(index)
        .replace(
            "<svg ",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" ",
        )
        .replace("currentColor", "#f7f8ef");
    let tree = usvg::Tree::from_str(&xml, &usvg::Options::default())
        .map_err(|e| Error::new(E_FAIL, e.to_string()))?;
    let lease = otter_core::pixels::reserve(24 * 24 * 4)
        .ok_or_else(|| Error::new(E_FAIL, "Ruler icon pixel budget exhausted"))?;
    let mut pixmap = tiny_skia::Pixmap::new(24, 24)
        .ok_or_else(|| Error::new(E_FAIL, "Ruler icon allocation failed"))?;
    resvg::render_checked(
        &tree,
        tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    )
    .map_err(|e| Error::new(E_FAIL, format!("{e:?}")))?;
    let mut pixels = pixmap.take();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    crate::image_thumbnail::Thumbnail::from_image(&crate::image_decode::Image {
        width: 24,
        height: 24,
        pixels: otter_core::pixels::Pixels::from_reserved(pixels, lease),
    })
}
