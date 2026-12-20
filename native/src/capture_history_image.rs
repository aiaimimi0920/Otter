//! History stores PNGs with longest edge 240; background work prepares 240-pixel reuse and 64-pixel display images under the shared Pixels budget.
use crate::{image_decode::Image, image_thumbnail::Thumbnail};
use base64::{engine::general_purpose::STANDARD, Engine};

pub(crate) const EDGE: u32 = 240;
const PNG_KIND: &str = "data:image/png;base64";
#[derive(Clone)]
pub(crate) struct Preview {
    pub image: Image,
    pub small: Thumbnail,
}
pub(crate) fn size(width: u32, height: u32) -> Option<(u32, u32)> {
    scaled_size(width, height, EDGE)
}
fn scaled_size(width: u32, height: u32, edge: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let longest = width.max(height).max(edge) as u64;
    let scale =
        |value: u32| ((u64::from(value) * u64::from(edge) + longest / 2) / longest).max(1) as u32;
    Some((scale(width), scale(height)))
}
pub(crate) fn prepare(image: &Image) -> Result<Preview, String> {
    if crate::viewport::checked_image_bytes(image.width, image.height) != Some(image.pixels.len()) {
        return Err("Invalid capture history source".into());
    }
    let (width, height) = size(image.width, image.height).ok_or("Invalid history dimensions")?;
    resize(image, width, height)
}
fn resize(image: &Image, width: u32, height: u32) -> Result<Preview, String> {
    if (width, height) == (image.width, image.height) && image.pixels.is_compact() {
        return preview(image.clone());
    }
    let count = (width * height * 4) as usize;
    let lease = crate::pixels::reserve(count).ok_or("History pixel budget exhausted")?;
    let mut bytes = vec![0; count];
    for y in 0..height {
        for x in 0..width {
            let src = (((y * image.height / height) * image.width + x * image.width / width) * 4)
                as usize;
            let dst = ((y * width + x) * 4) as usize;
            bytes[dst..dst + 4].copy_from_slice(&image.pixels[src..src + 4]);
        }
    }
    preview(Image {
        width,
        height,
        pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
    })
}
fn preview(image: Image) -> Result<Preview, String> {
    let small = Thumbnail::from_image(&image).map_err(|error| error.to_string())?;
    Ok(Preview { image, small })
}
pub(crate) fn encode(image: &Image) -> Result<String, String> {
    if image.width > EDGE
        || image.height > EDGE
        || crate::viewport::checked_image_bytes(image.width, image.height)
            != Some(image.pixels.len())
    {
        return Err("Invalid history preview".into());
    }
    let _lease =
        crate::pixels::reserve(image.pixels.len()).ok_or("History encoding budget exhausted")?;
    let mut rgba = image.pixels.to_vec();
    otter_core::pixel_alpha::unpremultiply_pbgra_to_rgba_in_place(&mut rgba);
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(
            &mut bytes as &mut dyn std::io::Write,
            image.width,
            image.height,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(&rgba)
            .map_err(|e| e.to_string())?;
    }
    // Leave room in the 24 MiB JSON budget for 200 rows, OCR snippets and metadata.
    if bytes.len() > 75 * 1024 && image.width.max(image.height) > 128 {
        let (w, h) =
            scaled_size(image.width, image.height, 128).ok_or("Invalid history dimensions")?;
        return encode(&resize(image, w, h)?.image);
    }
    Ok(format!("{PNG_KIND},{}", STANDARD.encode(bytes)))
}
pub(super) fn normalize(url: &str) -> Result<Option<String>, String> {
    let (image, reusable_png) = decode_image(url)?;
    if reusable_png {
        Ok(None)
    } else {
        encode(&image).map(Some)
    }
}
pub(crate) fn decode_preview(url: &str) -> Result<Preview, String> {
    preview(decode_image(url)?.0)
}
fn decode_image(url: &str) -> Result<(Image, bool), String> {
    if url.len() > super::MAX_BYTES {
        return Err("History image exceeds input budget".into());
    }
    let (kind, payload) = url.split_once(',').ok_or("Invalid history data URL")?;
    if !matches!(
        kind,
        PNG_KIND
            | "data:image/jpeg;base64"
            | "data:image/bmp;base64"
            | "data:image/gif;base64"
            | "data:image/webp;base64"
    ) {
        return Err("History requires an embedded image".into());
    }
    let bytes = STANDARD
        .decode(payload)
        .map_err(|_| "Invalid history base64")?;
    Image::from_capture_history(&bytes, kind == PNG_KIND).map_err(|e| e.to_string())
}
#[cfg(test)]
pub(crate) fn capture(id: String, image: &Image, at: u64) -> Result<super::Screenshot, String> {
    capture_with_region(id, image, at, None, Vec::new())
}
#[cfg(test)]
pub(crate) fn capture_with_region(
    id: String,
    image: &Image,
    at: u64,
    region: Option<[i32; 4]>,
    monitors: Vec<[i32; 4]>,
) -> Result<super::Screenshot, String> {
    let origin = region.map(|r| [r[0], r[1]]);
    capture_entry(id, image, at, origin, region, monitors, None)
}
pub(crate) fn capture_entry(
    id: String,
    image: &Image,
    at: u64,
    origin: Option<[i32; 2]>,
    region: Option<[i32; 4]>,
    monitors: Vec<[i32; 4]>,
    source_app: Option<String>,
) -> Result<super::Screenshot, String> {
    let preview = prepare(image)?;
    let full = super::originals::encode_png(image)?;
    let original_digest = Some(super::originals::digest(&full));
    Ok(super::Screenshot {
        id,
        thumbnail: encode(&preview.image)?,
        width: image.width,
        height: image.height,
        at,
        origin: origin.or_else(|| region.map(|r| [r[0], r[1]])),
        region,
        monitors,
        preview: Some(preview),
        original_digest,
        ocr_text: None,
        source_app: source_app.as_deref().and_then(super::normalize_source_app),
        vector_digest: None,
        pending_original: Some(full),
        pending_vectors: None,
        key: Default::default(),
    })
}
