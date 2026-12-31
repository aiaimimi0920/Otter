//! Palette pixels enter exclusively through the committed, flattened display pipeline.
use super::{display_snapshot, export::style::Snapshot, image::Image, Apartment, State};
use crate::{
    editor::Editor,
    pixels::{self, Pixels, Storage},
};
use otter_core::palette_oklab::{extract_top_palette, Palette, SAMPLE_BYTES};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Weak,
};
use windows::{
    core::{Error, Result},
    Win32::{
        Foundation::{E_ABORT, E_INVALIDARG, E_OUTOFMEMORY, WINCODEC_ERR_BADIMAGE},
        Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory, WICRect},
        System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER},
    },
};

#[derive(Clone)]
pub(super) struct Evidence {
    stamp: display_snapshot::Stamp,
    base: Weak<Storage>,
}

fn available(state: &State) -> bool {
    if state
        .resolved_display
        .try_borrow()
        .map_or(true, |frame| frame.is_some())
        || state
            .pending_adoption
            .try_borrow()
            .map_or(true, |pending| pending.is_some())
        || state.anim_active.get()
        || state.click.active()
        || state.group_hidden.get()
        || state.shake.hidden.get()
        || super::pin_image_wipe::active(state)
    {
        return false;
    }
    state.canvas.try_borrow().is_ok_and(|c| {
        c.pinned
            && !c.live_pin
            && !c.crop_mode
            && c.minified.is_none()
            && c.image.is_some()
            // Translation peek is presentation-only; never turn a temporary
            // view of the underlying text into a persistent palette or card.
            && !c.translation.as_ref().is_some_and(|t| t.current(&c, None) && t.peek())
    })
}

pub(super) fn can_start(state: &State) -> bool {
    available(state)
        && display_snapshot::ready(state)
        && state
            .pin_palette_empty
            .borrow()
            .as_ref()
            .is_none_or(|empty| !empty.current(state))
}

impl Evidence {
    pub(super) fn current(&self, state: &State) -> bool {
        self.matches_overlay_source(state) && display_snapshot::ready(state)
    }

    // An inline draft blocks publication, not the identity of the committed pixels
    // behind its editor. Stamp::matches still rejects unsettled raster operations.
    pub(super) fn matches_overlay_source(&self, state: &State) -> bool {
        if !available(state) || state.inline_text.borrow().is_some() {
            return false;
        }
        let c = state.canvas.borrow();
        self.stamp.matches(&c, None)
            && c.image
                .as_ref()
                .is_some_and(|im| self.base.ptr_eq(&im.pixels.downgrade()))
    }
}

pub(super) struct Source {
    image: Image,
    editor: Editor,
    style: Snapshot,
    opacity: f32,
    pub(super) bounds: [f32; 4],
}

impl Source {
    /// Construct a frozen printable/exportable source directly from an in-memory PBGRA image.
    pub(super) fn from_frozen_image(image: Image) -> Self {
        let bounds = [0.0, 0.0, image.width as f32, image.height as f32];
        Self {
            image,
            editor: Editor::default(),
            style: Snapshot::default(),
            opacity: 1.0,
            bounds,
        }
    }

    pub(super) fn display_available(state: &State) -> bool {
        available(state)
    }
    pub(super) fn capture(state: &State) -> Option<(Self, Evidence)> {
        if !can_start(state) {
            return None;
        }
        Self::capture_display(state)
    }
    /// Editing uses the same committed crop, translation and annotations as
    /// display capture. Window opacity remains a presentation setting; baking
    /// it into the new base would attenuate untouched pixels on every edit.
    pub(super) fn capture_document(state: &State) -> Option<(Self, Evidence)> {
        let (mut source, evidence) = Self::capture_display(state)?;
        source.opacity = 1.0;
        Some((source, evidence))
    }
    /// A linked tutorial owns a detached editable snapshot, not the pin HWND.
    /// Reopening restores vector strokes on their clean base, not the flattened preview.
    pub(super) fn tutorial_pin(&self) -> Result<super::open_image::PreparedDocument> {
        let mut doc = super::sop_review_export::Pin {
            image: self.image.clone(),
            masks: Vec::new(),
        }
        .prepare()?;
        doc.editable = Some(super::clipboard_editable::Prepared {
            fresh_text: false,
            editor: self.editor.export_snapshot(),
            opacity: 1.,
            frame_style: self.style.style.clone(),
        });
        Ok(doc)
    }
    pub(super) fn tutorial_base(&self) -> &crate::pixels::Pixels {
        self.editor.layers().map_or(&self.image.pixels, |l| &l.base)
    }
    pub(super) fn tutorial_capture(state: &State) -> Option<Self> {
        if !display_snapshot::ready(state)
            || state.resolved_display.borrow().is_some()
            || state.pending_adoption.borrow().is_some()
            || state.canvas.borrow().live_pin
        {
            return None;
        }
        let (mut source, _) = Self::committed(state)?;
        source.opacity = 1.;
        Some(source)
    }
    pub(super) fn capture_display(state: &State) -> Option<(Self, Evidence)> {
        // A derived display, wipe or pending redaction is never a reason to fall back to the raw image.
        if !available(state) || !display_snapshot::ready(state) {
            return None;
        }
        Self::committed(state)
    }
    fn committed(state: &State) -> Option<(Self, Evidence)> {
        let c = state.canvas.borrow();
        let evidence = Evidence {
            stamp: display_snapshot::Stamp::geometry(&c),
            base: c.image.as_ref()?.pixels.downgrade(),
        };
        let (image, editor) = display_snapshot::capture(&c, None)?;
        let (width, height) = editor
            .layers()
            .map_or((image.width, image.height), |layers| layers.size);
        let bounds = editor
            .annotation_frame()
            .map_or([0., 0., width as f32, height as f32], |r| {
                [r.x as f32, r.y as f32, r.width as f32, r.height as f32]
            });
        Some((
            Self {
                image,
                editor,
                style: Snapshot::capture_output(&c, None),
                opacity: c.normal_opacity,
                bounds,
            },
            evidence,
        ))
    }
    pub(super) fn has_non_redaction_overlays(&self) -> bool {
        self.style.translation.is_some()
            || self
                .editor
                .elements()
                .iter()
                .any(|s| !crate::editor::is_privacy_redaction(s))
    }

    /// Image-space selection on a detached document. Plain screenshots need only
    /// the selected scanlines. Never read through a mask, translation or layer.
    pub(super) fn text_region(mut self, rect: crate::crop_geometry::Rect) -> Option<Image> {
        let (w, h) = (rect.width as usize, rect.height as usize);
        if !(3..=4096).contains(&w) || !(6..=1024).contains(&h) || w * h > 1_048_576 {
            return None;
        }
        let (x, y) = (rect.x as usize, rect.y as usize);
        let layers = self.editor.layers();
        let (size, base) = layers.map_or(
            ((self.image.width, self.image.height), &self.image.pixels),
            |l| (l.size, &l.base),
        );
        let stride = size.0 as usize;
        if self.style.translation.is_none()
            && self.editor.elements().is_empty()
            && layers.is_none_or(|l| l.annotations.is_none())
            && self
                .editor
                .crop_view()
                .is_none_or(|v| v.legacy_pixels.is_none())
            && self
                .editor
                .full_logical_frame()
                .is_none_or(|r| r.width == size.0 as f64 && r.height == size.1 as f64)
            && x + w <= stride
            && y + h <= size.1 as usize
        {
            let (mut bytes, lease) = buffer(w * h * 4).ok()?;
            for (i, row) in bytes.chunks_exact_mut(w * 4).enumerate() {
                let start = ((y + i) * stride + x) * 4;
                row.copy_from_slice(base.get(start..start + w * 4)?);
            }
            return Some(Image {
                width: w as u32,
                height: h as u32,
                pixels: Pixels::from_reserved(bytes, lease),
            });
        }
        // A bounded export of the selected area keeps repaired/covered pixels
        // authoritative. Do not fall back to the base on composition failure.
        let frame = self
            .editor
            .annotation_frame()
            .unwrap_or(self.editor.visible_frame()?);
        self.editor
            .crop_to(crate::crop_geometry::Rect {
                x: rect.x - frame.x,
                y: rect.y - frame.y,
                ..rect
            })
            .ok()?;
        self.style.zoom = None;
        self.style.beautify = None;
        self.style.style = Default::default();
        self.compose(&AtomicBool::new(false)).ok()
    }

    /// Recognition works in visible source coordinates. Never include the pin's
    /// decorative frame, nor read through a mask, a correction or a crop.
    pub(super) fn recognition_pixels(mut self, stop: &AtomicBool) -> Result<Image> {
        cancelled(stop)?;
        if self.editor.layers().is_none()
            && self.editor.annotation_frame().is_none()
            && self.editor.elements().is_empty()
            && self.style.translation.is_none()
        {
            return Ok(self.image);
        }
        self.style.style = Default::default();
        self.compose(stop)
    }
    pub(super) fn compose_clean_base(&self, stop: &AtomicBool) -> Result<Image> {
        cancelled(stop)?;
        let mut style = self.style.clone();
        style.translation = None;
        Self {
            image: self.image.clone(),
            editor: self.editor.clean_base_snapshot(),
            style,
            opacity: self.opacity,
            bounds: self.bounds,
        }
        .compose(stop)
    }

    pub(super) fn compose_dual(&self, stop: &AtomicBool) -> Result<(Image, Option<Image>)> {
        if !self.has_non_redaction_overlays() {
            return Ok((self.compose(stop)?, None));
        }
        let clean = self.compose_clean_base(stop)?;
        cancelled(stop)?;
        let guide = self.compose(stop)?;
        Ok((clean, Some(guide)))
    }

    pub(super) fn compose(&self, stop: &AtomicBool) -> Result<Image> {
        let _apartment = Apartment::new()?;
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let composed =
            self.style
                .compose_cancellable(&self.image, &self.editor, &wic, self.opacity, stop)?;
        let (mut width, mut height) = (0, 0);
        unsafe {
            composed.bitmap.GetSize(&mut width, &mut height)?;
        }
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let count = crate::viewport::checked_image_bytes(width, height)
            .filter(|_| stride != 0 && height != 0)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let (mut bytes, lease) = buffer(count)?;
        let rows = (262144 / stride).max(1);
        for (i, strip) in bytes.chunks_mut((rows * stride) as usize).enumerate() {
            cancelled(stop)?;
            let rect = WICRect {
                X: 0,
                Y: (i as u32 * rows) as i32,
                Width: width as i32,
                Height: (strip.len() / stride as usize) as i32,
            };
            unsafe {
                composed.bitmap.CopyPixels(&rect, stride, strip)?;
            }
        }
        cancelled(stop)?;
        Ok(Image {
            width,
            height,
            pixels: Pixels::from_reserved(bytes, lease),
        })
    }
}

pub(super) fn buffer(len: usize) -> Result<(Vec<u8>, crate::byte_budget::Lease)> {
    let mut lease = pixels::reserve(len).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|_| Error::from(E_OUTOFMEMORY))?;
    if !lease.grow_to(data.capacity()) {
        return Err(E_OUTOFMEMORY.into());
    }
    data.resize(len, 0);
    Ok((data, lease))
}

pub(super) fn cancelled(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Acquire) {
        Err(E_ABORT.into())
    } else {
        Ok(())
    }
}

pub(super) fn extract(image: &Image) -> Result<Option<Palette>> {
    let _samples = pixels::reserve(SAMPLE_BYTES).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
    let [width, height] = [image.width as usize, image.height as usize];
    if crate::viewport::checked_image_bytes(image.width, image.height) != Some(image.pixels.len()) {
        return Err(WINCODEC_ERR_BADIMAGE.into());
    }
    Ok(extract_top_palette(&image.pixels, width, height, width * 4))
}

pub(super) fn labels(image: &Image, palette: &Palette, stop: &AtomicBool) -> Result<Pixels> {
    let (mut labels, lease) = buffer(image.pixels.len() / 4)?;
    // A small fixed direct-mapped cache pays for OKLab once per repeated PBGRA value.
    let mut cache = [(0u32, 255u8); 4096];
    for (row, pixels) in labels
        .chunks_mut(image.width as usize)
        .zip(image.pixels.chunks_exact(image.width as usize * 4))
    {
        cancelled(stop)?;
        for (out, pixel) in row.iter_mut().zip(pixels.chunks_exact(4)) {
            let key = u32::from_le_bytes(pixel.try_into().expect("PBGRA pixel"));
            let slot = (key.wrapping_mul(0x9e3779b9) >> 20) as usize;
            if cache[slot].0 != key {
                cache[slot] = (key, palette.classify(pixel));
            }
            *out = cache[slot].1;
        }
    }
    Ok(Pixels::from_reserved(labels, lease))
}
