//! Redesigned centered geometric glyphs for the pixel ruler toolbar and clean corner-free popup thumbnails.
pub(super) fn clean_source(index: usize) -> &'static str {
    match index {
        // 0: Line segment ruler (caliper endpoints + horizontal axis)
        0 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M3.8 7.5v9M20.2 7.5v9M3.8 12h16.4"/><path d="m7.2 9.4-3 2.6 3 2.6M16.8 9.4l3 2.6-3 2.6"/></svg>"#
        }
        // 1: Angle ruler (vertex, two rays, and degree arc)
        1 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M15.8 5.2 5.4 18.6h14.4"/><path d="M13 18.6a7.6 7.6 0 0 0-2.9-5.9"/><circle cx="5.4" cy="18.6" r="1.35" fill="currentColor" stroke="none"/></svg>"#
        }
        // 2: Visibility::Always (centered geometric eye)
        2 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12C5.2 6.8 8.4 5.8 12 5.8C15.6 5.8 18.8 6.8 21.5 12C18.8 17.2 15.6 18.2 12 18.2C8.4 18.2 5.2 17.2 2.5 12Z"/><circle cx="12" cy="12" r="2.6"/></svg>"#
        }
        // 3: Visibility::Measuring (centered eye with mute slash)
        3 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M9.8 6.1A9.8 9.8 0 0 1 12 5.8c3.6 0 7 1.2 9.5 6.2a14 14 0 0 1-3.1 3.9M6.2 8.4A14 14 0 0 0 2.5 12c2.5 5 5.9 6.2 9.5 6.2a9.8 9.8 0 0 0 4.1-.9"/><path d="M4.2 19.8 19.8 4.2"/></svg>"#
        }
        // 4: Visibility::Export (image frame with ruler & check mark)
        4 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="2.4"/><path d="M7 15.5h10M7 12.2h3.8"/><path d="m13.6 10.6 1.8 1.8 3.2-3.3"/></svg>"#
        }
        // 5: Single ruler toggle (balanced rounded badge with numeral 1)
        5 => {
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="4.5" y="4.5" width="15" height="15" rx="3.2"/><path d="M10.4 9.6 12.2 8v8M9.8 16h4.8"/></svg>"#
        }
        _ => unreachable!("closed ruler glyph set"),
    }
}

pub(super) fn button(index: usize) -> neuro_mini_ui::Icon {
    neuro_mini_ui::Icon::svg(clean_source(index))
}

pub(super) fn split_visibility_button(vis_index: usize, expanded: bool) -> neuro_mini_ui::Icon {
    match (vis_index, expanded) {
        (0, false) => neuro_mini_ui::Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12C5.2 6.8 8.4 5.8 12 5.8C15.6 5.8 18.8 6.8 21.5 12C18.8 17.2 15.6 18.2 12 18.2C8.4 18.2 5.2 17.2 2.5 12Z"/><circle cx="12" cy="12" r="2.6"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (0, true) => neuro_mini_ui::Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12C5.2 6.8 8.4 5.8 12 5.8C15.6 5.8 18.8 6.8 21.5 12C18.8 17.2 15.6 18.2 12 18.2C8.4 18.2 5.2 17.2 2.5 12Z"/><circle cx="12" cy="12" r="2.6"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (1, false) => neuro_mini_ui::Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M9.8 6.1A9.8 9.8 0 0 1 12 5.8c3.6 0 7 1.2 9.5 6.2a14 14 0 0 1-3.1 3.9M6.2 8.4A14 14 0 0 0 2.5 12c2.5 5 5.9 6.2 9.5 6.2a9.8 9.8 0 0 0 4.1-.9"/><path d="M4.2 19.8 19.8 4.2"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (1, true) => neuro_mini_ui::Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M9.8 6.1A9.8 9.8 0 0 1 12 5.8c3.6 0 7 1.2 9.5 6.2a14 14 0 0 1-3.1 3.9M6.2 8.4A14 14 0 0 0 2.5 12c2.5 5 5.9 6.2 9.5 6.2a9.8 9.8 0 0 0 4.1-.9"/><path d="M4.2 19.8 19.8 4.2"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (_, false) => neuro_mini_ui::Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="2.4"/><path d="M7 15.5h10M7 12.2h3.8"/><path d="m13.6 10.6 1.8 1.8 3.2-3.3"/><path d="M20.5 22.5 25.5 27.5 30.5 22.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
        (_, true) => neuro_mini_ui::Icon::svg(
            r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3.5" y="4.5" width="17" height="15" rx="2.4"/><path d="M7 15.5h10M7 12.2h3.8"/><path d="m13.6 10.6 1.8 1.8 3.2-3.3"/><path d="M20.5 27.5 25.5 22.5 30.5 27.5Z" fill="currentColor" stroke="none"/></svg>"#,
        ),
    }
}

pub(super) fn thumbnail(index: usize) -> windows::core::Result<crate::image_thumbnail::Thumbnail> {
    use resvg::{tiny_skia, usvg};
    use windows::{core::Error, Win32::Foundation::E_FAIL};
    // Menu thumbnails use the clean corner-free SVG glyphs: no baked-in dropdown triangles inside menu rows.
    let xml = clean_source(index)
        .replace(
            "<svg ",
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\" ",
        )
        .replace(
            "currentColor",
            &format!("#{:06x}", crate::desktop::chrome_skin::text()),
        );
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
