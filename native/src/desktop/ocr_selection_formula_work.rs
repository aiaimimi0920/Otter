//! Worker-side source cropping and read-order reconstruction. Never upload
//! the selected strings; they are kept locally to preserve punctuation and prose.
use super::*;
use crate::loom_extension_session::{EffectKind, Image, Outcome, Prepared};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

#[path = "ocr_selection_formula_stitch.rs"]
mod matching;
use matching::stitch;

pub(in crate::desktop) struct Upload {
    pub(super) source: d::pin_palette_source::Source,
    pub(super) mode: Mode,
    pub(super) revision: u64,
}
pub(in crate::desktop) struct Plan {
    revision: u64,
    size: [u32; 2],
    mode: Mode,
    glyphs: Vec<Rect>,
}
pub(in crate::desktop) enum Delivery {
    Scan(usize),
    Copy {
        plain: String,
        html: Option<String>,
        key: &'static str,
        count: usize,
    },
}

// Selection rectangles are client DIPs, whereas the plugin receives pixels of
// the flattened, committed crop. Zoom, window DPI and annotation origin differ.
struct Transform {
    viewport: Viewport,
    bounds: [f32; 4],
    size: [u32; 2],
}
impl Transform {
    fn pixels(&self, r: Rect) -> Wire<Rect> {
        let [x, y, w, h] = self.bounds;
        let [width, height] = self.size.map(|v| v as f32);
        let v = self.viewport;
        let map_x = |p: f32| ((p - v.origin.x) / v.scale - x) * width / w;
        let map_y = |p: f32| ((p - v.origin.y) / v.scale - y) * height / h;
        let p = Rect {
            left: map_x(r.left),
            top: map_y(r.top),
            right: map_x(r.right),
            bottom: map_y(r.bottom),
        };
        if ![p.left, p.top, p.right, p.bottom]
            .into_iter()
            .all(f32::is_finite)
        {
            return Err(Error::Wire);
        }
        Ok(p.intersect(Rect::from_box([0., 0.], [width, height])))
    }
    fn region(&self, boxes: &[Rect]) -> Wire<(RECT, Vec<Value>)> {
        let mut rect = RECT {
            left: self.size[0] as i32,
            top: self.size[1] as i32,
            right: 0,
            bottom: 0,
        };
        let mut rows = Vec::with_capacity(boxes.len());
        for &r in boxes {
            let p = self.pixels(r)?;
            if p.empty() {
                return Err(Error::Unavailable);
            }
            let left = p.left.floor() as i32;
            let top = p.top.floor() as i32;
            let right = p.right.ceil() as i32;
            let bottom = p.bottom.ceil() as i32;
            rect.left = rect.left.min((left - 6).max(0));
            rect.top = rect.top.min((top - 6).max(0));
            rect.right = rect.right.max((right + 6).min(self.size[0] as i32));
            rect.bottom = rect.bottom.max((bottom + 6).min(self.size[1] as i32));
            rows.push((left, top, right - left, bottom - top));
        }
        if rows.is_empty() {
            return Err(Error::Unavailable);
        }
        let rows = rows
            .into_iter()
            .map(|(x, y, w, h)| json!({"left":x-rect.left,"top":y-rect.top,"width":w,"height":h}))
            .collect();
        Ok((rect, rows))
    }
}
fn bounded(w: u32, h: u32) -> Wire<()> {
    if w == 0 || h == 0 || w > 16_384 || h > 16_384 || u64::from(w) * u64::from(h) > 16_777_216 {
        Err(Error::Limit)
    } else {
        Ok(())
    }
}
// Pix2Text expects ink on paper. Only change a dark, text-like selection
// after cropping the committed composite; never touch a pin or the OCR cache.
fn model_crop(source: &d::image::Image, rect: RECT, stop: &AtomicBool) -> Wire<d::image::Image> {
    if stop.load(Ordering::Acquire) {
        return Err(Error::Cancelled);
    }
    let mut crop = d::capture_crop::crop(source, rect).map_err(|_| Error::Limit)?;
    let luma = |p: &[u8]| ((29 * p[0] as u16 + 150 * p[1] as u16 + 77 * p[2] as u16) >> 8) as u8;
    let (mut samples, mut dark, mut light) = (0, 0, 0);
    let stride = (crop.pixels.len() / (4 * 16384)).max(1);
    for p in crop.pixels.chunks_exact(4).step_by(stride) {
        samples += 1;
        // Transparent margins are neither dark paper nor visible strokes.
        if p[3] >= 224 {
            let v = luma(p);
            dark += i32::from(v <= 96);
            light += i32::from(v >= 148);
        }
    }
    if dark * 4 < samples * 3 || light < (samples / 500).max(4) {
        return Ok(crop);
    }
    // Partial crops already own their buffer. A whole-frame crop can share
    // pixels with the source, so acquire a bounded, private copy before writing.
    if crop.pixels.as_mut_unique().is_none() {
        let len = crop.pixels.len();
        let mut lease = crate::pixels::reserve(len).ok_or(Error::Limit)?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(len).map_err(|_| Error::Limit)?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(Error::Limit);
        }
        bytes.extend_from_slice(&crop.pixels);
        crop.pixels = crate::pixels::Pixels::from_reserved(bytes, lease);
    }
    let pixels = crop.pixels.as_mut_unique().ok_or(Error::Unavailable)?;
    for block in pixels.chunks_mut(64 * 1024) {
        if stop.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        for p in block.chunks_exact_mut(4) {
            // PBGRA: invert against alpha, not 255. Grayscale also keeps
            // cyan and yellow ink distinct from the lightened background.
            let inverted = p[3].saturating_sub(luma(p));
            p[..3].fill(inverted);
        }
    }
    Ok(crop)
}

impl Upload {
    pub(in crate::desktop) fn prepare(
        self: Box<Self>,
        stop: &AtomicBool,
    ) -> Wire<(Prepared, Plan)> {
        let Self {
            source,
            mode,
            revision,
        } = *self;
        let bounds = source.bounds;
        let image = source
            .recognition_pixels(stop)
            .map_err(|_| Error::Unavailable)?;
        let mut glyphs = Vec::new();
        let (image, input) = match &mode {
            Mode::Copy(s) => {
                let transform = Transform {
                    bounds,
                    size: [image.width, image.height],
                    viewport: s.viewport,
                };
                let (rect, rows) = transform.region(&s.boxes)?;
                bounded(
                    (rect.right - rect.left) as u32,
                    (rect.bottom - rect.top) as u32,
                )?;
                glyphs.reserve(s.parts.len());
                for (_, r, _) in &s.parts {
                    let p = transform.pixels(*r)?;
                    let (dx, dy) = (rect.left as f32, rect.top as f32);
                    glyphs.push(Rect {
                        left: p.left - dx,
                        top: p.top - dy,
                        right: p.right - dx,
                        bottom: p.bottom - dy,
                    });
                }
                let crop = model_crop(&image, rect, stop)?;
                (crop, json!({"sourceRevision":revision,"boxes":rows}))
            }
            Mode::Scan(prior) => {
                bounded(image.width, image.height)?;
                (
                    image,
                    json!({"sourceRevision":revision,"priorRevision":prior}),
                )
            }
        };
        let size = [image.width, image.height];
        let png = d::export::png_raw(&image, stop).map_err(|_| Error::Limit)?;
        let prepared = Prepared::new(input)?.image(Image::new("image/png", &png)?);
        Ok((
            prepared,
            Plan {
                revision,
                size,
                mode,
                glyphs,
            },
        ))
    }
}
impl Plan {
    pub(in crate::desktop) fn convert(
        self,
        outcome: &Outcome,
        catalog: &Snapshot,
    ) -> Wire<Box<Delivery>> {
        let [effect] = outcome.effects() else {
            return Err(Error::Wire);
        };
        let a = effect.payload();
        let ty = a["typeId"].as_str().ok_or(Error::Wire)?;
        let prior = match &self.mode {
            Mode::Copy(_) => 0,
            Mode::Scan(prior) => *prior,
        };
        if outcome.plugin() != OCR_STRUCTURED
            || outcome.generation() != catalog.generation()
            || *effect.kind() != EffectKind::AttachmentUpsert
            || a["attachmentId"] != ATTACHMENT
            || !matches!(ty, structured::STRUCTURED_FORMULA | structured::FORMULA)
            || !catalog.declares(outcome.scope(), "dataTypes", ty)
            || a["schemaVersion"] != "1"
            || a["priorRevision"] != prior
            || a["revision"] != prior + 1
            || a.get("rendererId").is_some()
            || a.get("resourceRefs")
                .is_some_and(|r| !r.as_array().is_some_and(Vec::is_empty))
        {
            return Err(Error::Wire);
        }
        let formulas =
            structured::formulas(&a["payload"], self.revision, self.size).ok_or(Error::Wire)?;
        let output = match self.mode {
            Mode::Scan(_) => Delivery::Scan(formulas.len()),
            Mode::Copy(s) => {
                let (segments, count, _) = stitch(&s.parts, &self.glyphs, formulas);
                if count == 0 {
                    return Err(Error::Unavailable);
                }
                let (plain, html, key) = s.target.render(&segments, false);
                Delivery::Copy {
                    plain,
                    html,
                    key,
                    count,
                }
            }
        };
        Ok(Box::new(output))
    }
}

// Only the current document's visible, typed attachment may replace selected
// glyphs. This is an inert local read, not permission to invoke the plugin.
pub(super) fn scanned(state: &State, boxes: &[Rect]) -> Option<Vec<structured::Formula>> {
    if boxes.is_empty() || boxes.len() > 256 {
        return None;
    }
    let doc = state.extension_document.borrow();
    let item = doc.store.items().iter().find(|i| {
        let a = &i.attachment;
        i.is_visible()
            && a.plugin() == OCR_STRUCTURED
            && a.id() == ATTACHMENT
            && a.schema() == "1"
            && matches!(
                a.type_id(),
                structured::STRUCTURED_FORMULA | structured::FORMULA
            )
    })?;
    let canvas = state.canvas.borrow();
    let (w, h) = d::display_snapshot::dimensions(&canvas, None)?;
    let mut results = structured::formulas(item.attachment.payload()?, doc.revision()?, [w, h])?;
    let view = canvas.viewport;
    let [x, y, width, height] = canvas
        .editor
        .annotation_frame()
        .map_or([0., 0., w as f32, h as f32], |r| {
            [r.x as f32, r.y as f32, r.width as f32, r.height as f32]
        });
    let (sx, sy) = (
        width * view.scale / w as f32,
        height * view.scale / h as f32,
    );
    results.retain_mut(|f| {
        let [l, t, w, h] = f.bounds;
        let left = view.origin.x + x * view.scale + l * sx;
        let top = view.origin.y + y * view.scale + t * sy;
        f.bounds = [left, top, w * sx, h * sy];
        let area = Rect::from_box([left, top], [w * sx, h * sy]);
        boxes.iter().any(|b| !b.intersect(area).empty())
    });
    (!results.is_empty()).then_some(results)
}

pub(super) fn cached(state: &State, selection: &Selection) -> Option<Vec<Segment>> {
    let formulas = scanned(state, &selection.boxes)?;
    matching::cached(
        &selection.parts,
        &selection.boxes,
        formulas,
        available(state),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ocr_selection_formula_dark_crop_only_changes_model_pixels() {
        let stop = AtomicBool::new(false);
        let full = RECT {
            left: 0,
            top: 0,
            right: 32,
            bottom: 16,
        };
        let mut bytes = [32, 24, 16, 255].repeat(32 * 16);
        for y in 2..14 {
            let n = (y * 32 + 8) * 4;
            bytes[n..n + 4].copy_from_slice(&[255, 200, 64, 255]);
        }
        bytes[4..8].copy_from_slice(&[12, 12, 12, 64]);
        bytes[8..12].fill(0);
        let mut source = d::image::Image {
            width: 32,
            height: 16,
            pixels: bytes.clone().into(),
        };
        for right in [16, 32] {
            let model = model_crop(&source, RECT { right, ..full }, &stop).unwrap();
            assert_eq!((model.width, model.height), (right as u32, 16));
            assert!(model.pixels[0] > 220);
            assert!(model.pixels[(right as usize * 2 + 8) * 4] < 105);
            assert_eq!(&model.pixels[4..12], &[52, 52, 52, 64, 0, 0, 0, 0]);
            assert_eq!(&source.pixels[..], &bytes);
        }
        for background in [[246, 246, 246, 255], [0, 0, 0, 0], [26, 26, 26, 255]] {
            source.pixels = background.repeat(32 * 16).into();
            let same = model_crop(&source, full, &stop).unwrap();
            assert!(same.pixels.same_storage(&source.pixels));
        }
        stop.store(true, Ordering::Release);
        assert!(matches!(
            model_crop(&source, full, &stop),
            Err(Error::Cancelled)
        ));
    }
    #[test]
    fn ocr_selection_formula_transforms_zoomed_crop_and_clamps_six_source_pixels() {
        let t = Transform {
            viewport: Viewport {
                origin: crate::viewport::Point { x: 10., y: 20. },
                scale: 2.,
            },
            bounds: [5., 4., 100., 50.],
            size: [100, 50],
        };
        let (r, rows) = t.region(&[Rect::from_box([22., 58.], [20., 8.])]).unwrap();
        assert_eq!([r.left, r.top, r.right, r.bottom], [0, 9, 17, 25]);
        assert_eq!(rows, [json!({"left":1,"top":6,"width":10,"height":4})]);
        let (r, _) = t
            .region(&[Rect::from_box([192., 112.], [50., 80.])])
            .unwrap();
        assert_eq!([r.left, r.top, r.right, r.bottom], [80, 36, 100, 50]);
        assert!(t.region(&[Rect::from_box([420., 50.], [5., 5.])]).is_err());
    }
    #[test]
    fn ocr_selection_formula_stitches_mixed_lines_instead_of_plugin_order() {
        let rect = |x| Rect::from_box([x, 0.], [6., 10.]);
        let parts: Vec<_> = ["甲 & ", "x", " ", "=", "，乙", "\n", "???", "。"]
            .iter()
            .enumerate()
            .map(|(i, t)| (t.to_string(), rect(i as f32 * 6.), i == 6))
            .collect();
        let glyphs: Vec<_> = parts.iter().map(|p| p.1).collect();
        let formula = |x, w, s: &str, display| structured::Formula {
            bounds: [x, 0., w, 10.],
            latex: s.into(),
            mathml: None,
            display,
        };
        let (segments, n, _) = stitch(
            &parts,
            &glyphs,
            vec![
                formula(36., 6., "y", true),
                formula(51., 4., "padding", false),
                formula(6., 18., "x=2", false),
            ],
        );
        assert_eq!(n, 2);
        assert_eq!(latex_text(&segments), "甲 & $x=2$，乙\n$$y$$。");
        assert!(word_html(&segments).contains("甲 &amp; <math"));
    }
}
