//! Decode one admitted input on the open worker. Carry transient region provenance until UI commit.
use super::*;
use crate::desktop::image::Image;
use otter_media::{anim_container_sniff::sniff_animated, anim_sequence::Sequence};
pub(super) fn load_input(
    input: Input,
    pinned: bool,
    cancel: &AtomicBool,
) -> std::result::Result<Option<PreparedDocument>, String> {
    let stopped = || cancel.load(Ordering::Acquire);
    if stopped() {
        return Ok(None);
    }
    let _apartment = Apartment::new().map_err(|e| e.to_string())?;
    let prepare = |image| PreparedDocument::from_image_with_cancel(image, pinned, stopped);
    let prepared = match input {
        Input::Stitch(job) => job.render(cancel).and_then(prepare),
        Input::TextCard(units) => crate::desktop::text_pin_builder::prepare(units, stopped),
        Input::Ordinary(captured, origin, region, meta) => {
            PreparedDocument::from_capture_with_cancel(
                captured,
                pinned,
                Some(origin),
                None,
                stopped,
            )
            .map(|mut p| {
                p.ordinary_region = region;
                p.ordinary_capture = true;
                let source = p
                    .capture_source
                    .as_mut()
                    .expect("ordinary capture provenance");
                source.naming = meta;
                // Masked selections deliberately carry no enclosing rectangle.
                source.repeat = p
                    .ordinary_region
                    .as_ref()
                    .and_then(crate::desktop::capture_monitors::RepeatArea::bind);
                p
            })
        }
        Input::WithContext(input) => {
            let (captured, origin, context) = *input;
            PreparedDocument::from_capture_with_cancel(
                captured,
                pinned,
                origin,
                Some(context),
                stopped,
            )
        }
        Input::Files(_) | Input::History(_) | Input::PreferAnimation(..) => {
            return Err("Batch input requires batch preparation".into())
        }
        Input::Image(image) | Input::PaletteCard(image, _) => prepare(image),
        Input::Editable(content, placement) => content.prepare(stopped).map(|mut p| {
            p.placement = placement;
            p
        }),
        Input::Captured(captured, origin) => {
            PreparedDocument::from_capture_with_cancel(captured, pinned, origin, None, stopped)
        }
        Input::AnimationFrame(input) => input.prepare(cancel),
        Input::File(path) => {
            if pinned {
                if let Some(animation) = animation_file(&path, &stopped)? {
                    return decoded(animation, stopped)
                        .map(Some)
                        .map_err(|e| e.to_string());
                }
            }
            Image::open_with_cancel(&path, &stopped).and_then(prepare)
        }
        Input::Encoded(bytes) => {
            if pinned && sniff_animated(&bytes).is_some() {
                let result = Sequence::decode(bytes, &stopped).map_err(|e| e.to_string())?;
                return result
                    .map(|seq| decoded(seq, stopped).map_err(|e| e.to_string()))
                    .transpose();
            }
            Image::from_encoded_with_cancel(&bytes, &stopped).and_then(prepare)
        }
        Input::Dib(bytes) => {
            crate::desktop::clipboard_dib::decode_with_cancel(&bytes, stopped).and_then(prepare)
        }
    };
    if stopped() {
        Ok(None)
    } else {
        prepared.map(Some).map_err(|e| e.to_string())
    }
}

pub(super) fn decoded(sequence: Sequence, stop: impl Fn() -> bool) -> Result<PreparedDocument> {
    let [width, height] = sequence.size();
    let image = Image {
        width,
        height,
        pixels: sequence.first().pixels,
    };
    if stop() {
        return Err(Error::new(E_ABORT, "Animation open cancelled"));
    }
    // The animation's stable HWND region is independent of changes in frame alpha.
    let mut document = PreparedDocument::from_image_with_cancel(image, false, stop)?;
    document.animation = Some(sequence);
    Ok(document)
}

pub(super) fn animation_file(
    path: &std::path::Path,
    stop: &dyn Fn() -> bool,
) -> std::result::Result<Option<Sequence>, String> {
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    animation_from_file(file, stop)
}

pub(super) fn animation_from_file(
    file: std::fs::File,
    stop: &dyn Fn() -> bool,
) -> std::result::Result<Option<Sequence>, String> {
    Sequence::decode_file(file, stop).map_err(|e| e.to_string())
}
