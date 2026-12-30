//! Both the HWND and WIC target consume the same ordered commands. Cache GPU
//! uploads by immutable storage, not by offsets, selections or the hover point.
use super::*;
use crate::{desktop, editor::scene_tree::PaintItem, pixels::Pixels};
use otter_core::layer_raster::Plane;
use windows::{core::Result, Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM};

#[derive(Default)]
pub(in crate::desktop) struct Planes(Vec<(Pixels, (u32, u32), ID2D1Bitmap)>);
impl Planes {
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
    unsafe fn upload(&mut self, target: &ID2D1RenderTarget, p: &Plane) -> Result<ID2D1Bitmap> {
        if let Some((_, _, bitmap)) = self
            .0
            .iter()
            .find(|(pixels, size, _)| *size == p.size && pixels.same_storage(&p.pixels))
        {
            return Ok(bitmap.clone());
        }
        let (width, height) = p.size;
        let bitmap = target.CreateBitmap(
            D2D_SIZE_U { width, height },
            Some(p.pixels.as_ptr().cast()),
            width * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )?;
        let bytes: usize = self.0.iter().map(|(p, _, _)| p.len()).sum();
        if bytes + p.pixels.len() <= 64 * 1024 * 1024 {
            self.0.push((p.pixels.clone(), p.size, bitmap.clone()));
        }
        Ok(bitmap)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn draw(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    editor: &Editor,
    viewport: Viewport,
    preview: Preview<'_>,
    cache: &mut Cache,
    pass: Pass<'_>,
    order: &[PaintItem],
    opacity: f32,
) -> Result<()> {
    cache.planes.0.retain(|(pixels, _, _)| {
        order
            .iter()
            .any(|item| matches!(item,PaintItem::Raster(p,..) if p.pixels.same_storage(pixels)))
    });
    for item in order {
        let (i, original) = match item {
            PaintItem::Raster(p, alpha, size) => {
                if *alpha == 0 {
                    continue;
                }
                let bitmap = cache.planes.upload(target, p)?;
                let left = viewport.origin.x + p.offset.0 as f32 * viewport.scale;
                let top = viewport.origin.y + p.offset.1 as f32 * viewport.scale;
                let rect = D2D_RECT_F {
                    left,
                    top,
                    right: left + size.0 as f32 * viewport.scale,
                    bottom: top + size.1 as f32 * viewport.scale,
                };
                target.DrawBitmap(
                    &bitmap,
                    Some(&rect),
                    opacity * (*alpha as f32 / 255.),
                    if *size == p.size {
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR
                    } else {
                        D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR
                    },
                    None,
                );
                continue;
            }
            PaintItem::Draft => match editor.draft().filter(|_| preview.draft) {
                Some(s) => (usize::MAX, s),
                None => continue,
            },
            PaintItem::Stroke(i) => {
                if preview.hidden == Some(*i) {
                    continue;
                }
                let Some(s) = editor.elements().get(*i) else {
                    continue;
                };
                (*i, s)
            }
        };
        let replacement = preview
            .group
            .binary_search_by_key(&i, |p| p.0)
            .ok()
            .map(|idx| &preview.group[idx].1)
            .or_else(|| preview.replacement.filter(|p| p.0 == i).map(|p| p.1));
        let s = replacement.unwrap_or(original);
        if pass.lower() && s.tool.render_rank() > 2 {
            continue;
        }
        let mut vp = viewport;
        if let Some((_, offset)) = preview.offset.filter(|p| p.0 == i) {
            vp.origin.x += offset.x * vp.scale;
            vp.origin.y += offset.y * vp.scale;
        }
        let _clip = s
            .visual_clip()
            .map(|r| desktop::render_frame::Clip::push(target, &visual_clip_rect(r, vp)));
        if s.tool == Tool::Magnifier {
            magnifier::draw(target, pass, s, vp)?;
        } else if s.tool.spotlight() {
            spotlight::draw(
                target,
                brush,
                editor.spotlight_percent(),
                editor.spotlight_blur_image(),
                viewport,
                cache,
                std::iter::once((s, vp, viewport)),
            )?;
        } else {
            let _wash = if s.tool.render_rank() == 0 {
                let (left, top, right, bottom) =
                    desktop::annotation_rotation::visible_bounds(target, 0.)?;
                let clip = crate::highlighter_bounds::Bounds {
                    left,
                    top,
                    right,
                    bottom,
                };
                let Some(bounds) =
                    crate::highlighter_bounds::visible(std::iter::once((i, s)), vp, None, clip)
                else {
                    continue;
                };
                Some(desktop::annotation_opacity::push_wash(target, bounds))
            } else {
                None
            };
            draw_stroke(
                target,
                brush,
                s,
                vp,
                replacement.is_none() && i != usize::MAX,
                cache,
                // A reordered plane stack has no single authoritative lower raster.
                None,
            )?;
        }
    }
    Ok(())
}
