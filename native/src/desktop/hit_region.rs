//! Use window regions to constrain cross-process mouse hits, not HTTRANSPARENT's same-thread forwarding semantics.
use super::State;
use crate::win_prelude::foundation::*;
use crate::win_prelude::gdi::*;
use crate::win_prelude::windowsandmessaging::*;
use crate::{
    alpha_region::{self, AlphaRegion},
    editor::Tool,
    image_projection::{Projection, Sampling},
    pixels::Pixels,
};
use std::{collections::HashMap, sync::Arc};
use windows::core::{Error, Result};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
#[path = "hit_region_minified.rs"]
mod minified;

type LayerMask = (Pixels, Arc<AlphaRegion>);
// Only immutable source-coordinate spans are shared. Retaining the owner
// keeps its address stable until this restore batch finishes.
#[derive(Default)]
pub(super) struct RestoreMasks(HashMap<(usize, u32, u32), LayerMask>);

fn layer_mask(
    pixels: &Pixels,
    size: (u32, u32),
    cache: Option<&mut RestoreMasks>,
    cancelled: &impl Fn() -> bool,
    invalid: &'static str,
) -> Result<LayerMask> {
    let key = (pixels.as_ptr() as usize, size.0, size.1);
    if let Some(mask) = cache.as_ref().and_then(|cache| cache.0.get(&key)) {
        if cancelled() {
            return Err(Error::new(E_ABORT, "Session mask preparation cancelled"));
        }
        return Ok(mask.clone());
    }
    let mask = alpha_region::build_layers_cancellable(size.0, size.1, pixels, None, cancelled)
        .ok_or_else(|| Error::new(E_INVALIDARG, invalid))?;
    if mask.conservative {
        eprintln!("native-hit-region: fragmented alpha uses bounded row spans");
    }
    let layer = (pixels.clone(), Arc::new(mask));
    if let Some(cache) = cache {
        cache
            .0
            .try_reserve(1)
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot cache restored hit mask"))?;
        cache.0.insert(key, layer.clone());
    }
    Ok(layer)
}

#[derive(Default)]
pub(super) struct HitRegion {
    source: Option<LayerMask>,
    annotations: Option<LayerMask>,
    annotation_size: (u32, u32),
    key: Option<Key>,
    display_identity: Option<std::sync::Arc<()>>,
}

#[path = "hit_region_extension.rs"]
mod extension;
#[path = "hit_region_frame.rs"]
mod frame;
use frame::Key;

impl HitRegion {
    pub(super) fn invalidate(&mut self) {
        self.key = None;
    }
    /// Network workers already prepared bounded alpha; retain independent local-annotation caches without UI rescans of new base images.
    pub(super) fn replace_source(&mut self, pixels: crate::pixels::Pixels, mask: AlphaRegion) {
        self.source = Some((pixels, Arc::new(mask)));
        self.key = None;
        self.display_identity = None;
    }
    pub(super) fn prepare(image: &super::image::Image) -> Result<Self> {
        Self::prepare_sized(image, None, (image.width, image.height))
    }
    #[cfg(test)]
    fn prepare_layers(
        image: &super::image::Image,
        annotations: Option<&crate::pixels::Pixels>,
    ) -> Result<Self> {
        Self::prepare_sized(image, annotations, (image.width, image.height))
    }
    fn prepare_sized(
        image: &super::image::Image,
        annotations: Option<&crate::pixels::Pixels>,
        annotation_size: (u32, u32),
    ) -> Result<Self> {
        Self::prepare_cancellable(
            image,
            annotations,
            annotation_size,
            crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
        )
    }
    pub(super) fn prepare_cancellable(
        image: &super::image::Image,
        annotations: Option<&crate::pixels::Pixels>,
        annotation_size: (u32, u32),
        cancelled: impl Fn() -> bool,
    ) -> Result<Self> {
        Self::prepare_with_cache(image, annotations, annotation_size, None, cancelled)
    }
    pub(super) fn prepare_with_cache(
        image: &super::image::Image,
        annotations: Option<&Pixels>,
        annotation_size: (u32, u32),
        mut cache: Option<&mut RestoreMasks>,
        cancelled: impl Fn() -> bool,
    ) -> Result<Self> {
        Ok(Self {
            source: Some(layer_mask(
                &image.pixels,
                (image.width, image.height),
                cache.as_deref_mut(),
                &cancelled,
                "Invalid pin hit mask",
            )?),
            annotations: annotations
                .map(|pixels| {
                    layer_mask(
                        pixels,
                        annotation_size,
                        cache,
                        &cancelled,
                        "Invalid annotation hit mask",
                    )
                })
                .transpose()?,
            key: None,
            display_identity: None,
            annotation_size,
        })
    }
}

struct OwnedRegion(HRGN);
impl Drop for OwnedRegion {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

impl OwnedRegion {
    fn checked(region: HRGN) -> Result<Self> {
        if region.is_invalid() {
            Err(Error::from_win32())
        } else {
            Ok(Self(region))
        }
    }
}

pub(super) use super::pin_window::preview::hit_update as update;
pub(super) unsafe fn update_visible(hwnd: HWND, state: &State) -> Result<()> {
    if state.click.active() {
        return Ok(());
    }
    rebuild(hwnd, state)
}
pub(super) unsafe fn rebuild(hwnd: HWND, state: &State) -> Result<()> {
    if state.canvas.borrow().minified.is_some() {
        return minified::update(hwnd, state);
    }
    let wipe = super::pin_image_wipe::active(state);
    // Borrow models only while generating regions; SetWindowRgn may synchronously send messages, so release every RefCell first.
    let prepared = {
        let canvas = state.canvas.borrow();
        if !canvas.pinned {
            return Ok(());
        }
        let display = state.resolved_display.borrow();
        let empty = crate::editor::Editor::default();
        let editor = display.as_ref().map_or(&canvas.editor, |frame| {
            frame.editor.as_deref().unwrap_or(&empty)
        });
        let committed = editor.layers().map(|layers| super::image::Image {
            width: layers.size.0,
            height: layers.size.1,
            pixels: layers.base.clone(),
        });
        let annotations = editor
            .layers()
            .and_then(|layers| layers.annotations.as_ref());
        let image = display
            .as_ref()
            .map(|frame| &frame.image)
            .or(committed.as_ref())
            .or(canvas.image.as_ref());
        if image.is_none() && !wipe {
            return Ok(());
        }
        // A fixed admission rectangle avoids cropping changing alpha silhouettes
        // or the HUD; window pixels themselves remain transparent.
        let animation = state.anim_pin.borrow().is_some() && display.is_none();
        let id = if animation {
            0
        } else {
            image.map_or(0, |image| image.pixels.as_ptr() as usize)
        };
        let annotation_size = editor.layers().map_or_else(
            || image.map_or((0, 0), |i| (i.width, i.height)),
            |layers| layers.annotation_dimensions(),
        );
        let dpi = GetDpiForWindow(hwnd);
        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client)?;
        let key = Key {
            source: id,
            revision: if animation { 0 } else { editor.revision() },
            pan: canvas.tool == Tool::Pan,
            wipe: wipe || animation,
            client: (client.right as u32, client.bottom as u32),
            dpi,
            viewport: canvas.viewport,
            minified: None,
            base_projection: editor.raster_base_projection(),
            style: canvas.frame_style,
            overlay: extension::identity(state),
        };
        let mut cache = state.hit_region.borrow_mut();
        if cache.key == Some(key) && state.pin_resize.rect.get().is_none() {
            return Ok(());
        }
        let region = if wipe || animation || canvas.tool != Tool::Pan {
            OwnedRegion::checked(CreateRectRgn(0, 0, client.right, client.bottom))?
        } else {
            let image = image.expect("checked ordinary hit region source");
            if cache
                .source
                .as_ref()
                .map(|(known, _)| known.as_ptr() as usize)
                != Some(id)
                || cache.annotation_size != annotation_size
                || match (&cache.annotations, annotations) {
                    (None, None) => false,
                    (Some((a, _)), Some(b)) => !a.same_storage(b),
                    _ => true,
                }
            {
                *cache = HitRegion::prepare_sized(image, annotations, annotation_size)?;
            }
            let region = raster_region(
                &cache,
                image.width,
                image.height,
                canvas.viewport.scale * dpi as f32 / 96.0,
                editor.annotation_frame(),
                key.base_projection,
            )?;
            add_annotations(
                &region,
                editor,
                (image.width, image.height),
                canvas.viewport.scale,
                dpi,
            )?;
            // Scale mask/vector regions in source coordinates, then translate uniformly and intersect with visible crop bounds.
            let factor = dpi as f32 / 96.0;
            let dx = (canvas.viewport.origin.x * factor).round() as i32;
            let dy = (canvas.viewport.origin.y * factor).round() as i32;
            if OffsetRgn(region.0, dx, dy) == RGN_ERROR {
                return Err(Error::from_win32());
            }
            if let Some(r) = editor.annotation_frame() {
                let scale = canvas.viewport.scale * factor;
                let clip = OwnedRegion::checked(CreateRectRgn(
                    (r.x as f32 * scale + dx as f32).floor() as i32,
                    (r.y as f32 * scale + dy as f32).floor() as i32,
                    ((r.x + r.width) as f32 * scale + dx as f32).ceil() as i32,
                    ((r.y + r.height) as f32 * scale + dy as f32).ceil() as i32,
                ))?;
                if CombineRgn(Some(region.0), Some(region.0), Some(clip.0), RGN_AND) == RGN_ERROR {
                    return Err(Error::from_win32());
                }
            }
            region
        };
        extension::add(&region, state, dpi)?;
        frame::apply(&region, key)?;
        cache.key = Some(key);
        region
    };
    if SetWindowRgn(hwnd, Some(prepared.0), false) == 0 {
        state.hit_region.borrow_mut().key = None;
        return Err(Error::from_win32());
    }
    // Windows owns successfully applied HRGNs; on failure, RAII deletes regions still owned by this process.
    std::mem::forget(prepared);
    Ok(())
}

unsafe fn source_region(
    mask: &AlphaRegion,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<OwnedRegion> {
    transformed_region(
        mask,
        width,
        height,
        XFORM {
            eM11: scale,
            eM22: scale,
            ..Default::default()
        },
    )
}

/// Map both layers into document-source coordinates independently; callers then apply common viewport translation/clipping.
unsafe fn raster_region(
    cache: &HitRegion,
    width: u32,
    height: u32,
    scale: f32,
    crop: Option<crate::crop_geometry::Rect>,
    projection: Option<Projection>,
) -> Result<OwnedRegion> {
    let mask = &cache.source.as_ref().unwrap().1;
    let region = match projection {
        Some(mapping) => projected_region(mask, (width, height), scale, mapping)?,
        None => source_region(mask, width, height, scale)?,
    };
    if let Some((_, mask)) = &cache.annotations {
        let frame = crop.unwrap_or(crate::crop_geometry::Rect {
            x: 0.0,
            y: 0.0,
            width: width as f64,
            height: height as f64,
        });
        let overlay = transformed_region(
            mask,
            cache.annotation_size.0,
            cache.annotation_size.1,
            XFORM {
                eM11: frame.width as f32 / cache.annotation_size.0 as f32 * scale,
                eM22: frame.height as f32 / cache.annotation_size.1 as f32 * scale,
                eDx: frame.x as f32 * scale,
                eDy: frame.y as f32 * scale,
                ..Default::default()
            },
        )?;
        if CombineRgn(Some(region.0), Some(region.0), Some(overlay.0), RGN_OR) == RGN_ERROR {
            return Err(Error::from_win32());
        }
    }
    Ok(region)
}

unsafe fn projected_region(
    mask: &AlphaRegion,
    size: (u32, u32),
    scale: f32,
    mapping: Projection,
) -> Result<OwnedRegion> {
    let Sampling::Region(Projection { source, target }) =
        Projection::clipped(mapping.source, mapping.target, size)
            .ok_or_else(|| Error::new(E_INVALIDARG, "Invalid projected hit region"))?
    else {
        return OwnedRegion::checked(CreateRectRgn(0, 0, 0, 0));
    };
    let edge = |value: f64| {
        // GDI regions accept signed 27-bit coordinates.
        (value * f64::from(scale))
            .round()
            .clamp(-67_108_864.0, 67_108_863.0) as i32
    };
    let bounds = RECT {
        left: edge(target.x),
        top: edge(target.y),
        right: edge(target.x + target.width),
        bottom: edge(target.y + target.height),
    };
    let map_x = |x: f64| edge(target.x + (x - source.x) / source.width * target.width);
    let map_y = |y: f64| edge(target.y + (y - source.y) / source.height * target.height);
    // Clip each alpha span before scaling. A tiny source region must not transform
    // distant, unrelated source pixels through an enormous affine matrix.
    let rects = mask.rectangles.iter().filter_map(|r| {
        let left = f64::from(r.left).max(source.x);
        let top = f64::from(r.top).max(source.y);
        let right = f64::from(r.right).min(source.x + source.width);
        let bottom = f64::from(r.bottom).min(source.y + source.height);
        if right <= left || bottom <= top {
            return None;
        }
        let r = RECT {
            left: map_x(left),
            top: map_y(top),
            right: map_x(right),
            bottom: map_y(bottom),
        };
        (r.right > r.left && r.bottom > r.top).then_some(r)
    });
    region_from_rects(mask.rectangles.len(), bounds, None, rects)
}

unsafe fn transformed_region(
    mask: &AlphaRegion,
    width: u32,
    height: u32,
    transform: XFORM,
) -> Result<OwnedRegion> {
    region_from_rects(
        mask.rectangles.len(),
        RECT {
            left: 0,
            top: 0,
            right: width as i32,
            bottom: height as i32,
        },
        Some(&transform),
        mask.rectangles.iter().map(|rect| RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }),
    )
}

unsafe fn region_from_rects(
    capacity: usize,
    bounds: RECT,
    transform: Option<&XFORM>,
    rects: impl Iterator<Item = RECT>,
) -> Result<OwnedRegion> {
    if capacity == 0 {
        return OwnedRegion::checked(CreateRectRgn(0, 0, 0, 0));
    }
    let header = std::mem::size_of::<RGNDATAHEADER>();
    let stride = std::mem::size_of::<RECT>();
    let bytes = header + capacity * stride;
    // u32 alignment covers RGNDATAHEADER/RECT, and every length comes from bounded rectangle lists.
    let mut storage = vec![0u32; bytes.div_ceil(4)];
    let data = storage.as_mut_ptr().cast::<RGNDATA>();
    let output = storage.as_mut_ptr().cast::<u8>().add(header).cast::<RECT>();
    let mut count = 0;
    for rect in rects {
        assert!(count < capacity);
        output.add(count).write(rect);
        count += 1;
    }
    if count == 0 {
        return OwnedRegion::checked(CreateRectRgn(0, 0, 0, 0));
    }
    (*data).rdh = RGNDATAHEADER {
        dwSize: header as u32,
        iType: RDH_RECTANGLES,
        nCount: count as u32,
        nRgnSize: (count * stride) as u32,
        rcBound: bounds,
    };
    OwnedRegion::checked(ExtCreateRegion(
        transform.map(std::ptr::from_ref),
        (header + count * stride) as u32,
        data,
    ))
}

#[path = "hit_region_annotations.rs"]
mod annotations;
use annotations::add_annotations;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "hit_region_tests.rs"]
mod tests;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "hit_region_boolean_tests.rs"]
mod boolean_mask_hit_region_tests;
