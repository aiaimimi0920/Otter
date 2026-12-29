//! Shared W3-2 per-frame effect pipeline (Auto-Zoom spring crop + single-bake Video Beautify +
//! smooth vector cursor + foreground Webcam PiP auto-scaling) for both preview and final export.
use crate::desktop::image::Image;
use otter_core::{
    record_auto_zoom::{crop_and_resample_bgra, AutoZoomCamera, CropRect, ZoomPlan},
    record_cursor_smooth::{composite_smooth_cursor, SmoothCursorSolver},
    record_pointer_log::{remap_zoom_plan, PointerLog},
    record_timeline_edits::TimelinePlan,
    record_video_beautify::{BakedVideoBackdrop, VideoBeautifyConfig},
    record_webcam_pip::{PipEdit, PipPlacement},
};
use otter_runtime::{
    pixels::{self, Pixels},
    record_session::webcam_track::WebcamOverlayTrack,
};
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desktop) struct ExportEffects {
    pub zoom: ZoomPlan,
    pub beautify: VideoBeautifyConfig,
    pub cursor_hidden: bool,
    pub pip_shrink: bool,
    pub pip_edit: PipEdit,
}

impl Default for ExportEffects {
    fn default() -> Self {
        Self {
            zoom: ZoomPlan::empty(),
            beautify: VideoBeautifyConfig::default(),
            cursor_hidden: false,
            pip_shrink: true,
            pip_edit: PipEdit::default(),
        }
    }
}

// Project the crop back into the source log's coordinate system. Resampling the
// log for each preview would both re-throttle it and change the filter response.
fn cursor_at(
    solver: &mut SmoothCursorSolver,
    log: &PointerLog,
    t: u32,
    mut crop: CropRect,
    src: [u32; 2],
    dst: [u32; 2],
    smooth: bool,
) -> otter_core::record_cursor_smooth::CursorFrame {
    let sx = log.viewport[0] as f32 / src[0].max(1) as f32;
    let sy = log.viewport[1] as f32 / src[1].max(1) as f32;
    crop.x *= sx;
    crop.w *= sx;
    crop.y *= sy;
    crop.h *= sy;
    if smooth {
        solver.sample(log, t, crop, dst)
    } else {
        otter_core::record_cursor_smooth::raw_cursor(log, t, crop, dst)
    }
}

pub(super) struct PreviewBakeCache {
    cfg: VideoBeautifyConfig,
    src_size: [u32; 2],
    baked: BakedVideoBackdrop,
}

pub(super) struct PreviewFrame {
    pub image: Image,
    pub crop: CropRect,
    pub inner: [u32; 4],
    pub pip: Option<PipPlacement>,
}

/// Render one live preview frame with Auto-Zoom + Beautify backdrop + smooth vector cursor.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_preview_frame(
    base: &Image,
    src_dim: [u32; 2],
    export_dim: [u32; 2],
    t_ms: u32,
    effects: &ExportEffects,
    pointer_log: Option<&PointerLog>,
    webcam: Option<&super::webcam_playback::Sample>,
    cache: &mut Option<PreviewBakeCache>,
) -> std::result::Result<PreviewFrame, String> {
    let bw = base.width.max(1);
    let bh = base.height.max(1);
    let cam = AutoZoomCamera::sample_at(&effects.zoom, [bw, bh], t_ms);
    let pip_zoom = if effects.pip_shrink { cam.zoom } else { 1.0 };
    let has_zoom = !effects.zoom.is_empty() && cam.zoom > 1.001;
    let has_cursor = effects.cursor_hidden && pointer_log.is_some();
    let ratio = (bw.max(bh) as f32 / src_dim[0].max(src_dim[1]).max(1) as f32).clamp(0.05, 2.0);
    if !has_zoom && !effects.beautify.enabled && !has_cursor && webcam.is_none() {
        return Ok(PreviewFrame {
            image: base.clone(),
            crop: cam.crop,
            inner: [0, 0, bw, bh],
            pip: None,
        });
    }
    let inner_bytes = (bw as usize) * (bh as usize) * 4;
    let inner_lease = pixels::reserve(inner_bytes).ok_or("preview zoom budget")?;
    let mut inner = vec![0u8; inner_bytes];
    if has_zoom {
        crop_and_resample_bgra(&base.pixels, [bw, bh], cam.crop, &mut inner, [bw, bh]);
    } else {
        inner.copy_from_slice(&base.pixels);
    }
    if has_cursor {
        if let Some(log) = pointer_log {
            let cf = cursor_at(
                &mut SmoothCursorSolver::new(),
                log,
                t_ms,
                cam.crop,
                [bw, bh],
                [bw, bh],
                effects.beautify.smooth_cursor,
            );
            composite_smooth_cursor(&mut inner, bw, bh, ratio.max(0.5), cf);
        }
    }
    if !effects.beautify.enabled {
        let pip = webcam
            .and_then(|p| p.paint(&mut inner, [bw, bh], export_dim, pip_zoom, effects.pip_edit));
        return Ok(PreviewFrame {
            image: Image {
                width: bw,
                height: bh,
                pixels: Pixels::from_reserved(inner, inner_lease),
            },
            crop: cam.crop,
            inner: [0, 0, bw, bh],
            pip,
        });
    }
    // Scale padding & corner radius proportionally to preview thumbnail size.
    let mut p_cfg = effects.beautify;
    p_cfg.padding = (f32::from(p_cfg.padding) * ratio).round() as u16;
    p_cfg.corner_radius = (f32::from(p_cfg.corner_radius) * ratio).round() as u16;
    let need_bake = cache
        .as_ref()
        .is_none_or(|c| c.cfg != p_cfg || c.src_size != [bw, bh]);
    if need_bake {
        let stop = AtomicBool::new(false);
        let baked = BakedVideoBackdrop::bake(
            Some((&base.pixels, [bw, bh])),
            [bw, bh],
            p_cfg,
            false,
            &stop,
        )
        .map_err(|e| e.to_string())?;
        *cache = Some(PreviewBakeCache {
            cfg: p_cfg,
            src_size: [bw, bh],
            baked,
        });
    }
    let baked = &cache.as_ref().unwrap().baked;
    let [ow, oh] = baked.out_size;
    let out_bytes = (ow as usize) * (oh as usize) * 4;
    let out_lease = pixels::reserve(out_bytes).ok_or("preview beautify budget")?;
    let mut out = vec![0u8; out_bytes];
    baked.compose_frame(&inner, &mut out);
    let pip =
        webcam.and_then(|p| p.paint(&mut out, [ow, oh], export_dim, pip_zoom, effects.pip_edit));
    Ok(PreviewFrame {
        image: Image {
            width: ow,
            height: oh,
            pixels: Pixels::from_reserved(out, out_lease),
        },
        crop: cam.crop,
        inner: baked.inner_rect,
        pip,
    })
}

/// Single-bake full-resolution export effect pipeline owning one static backdrop,
/// zoom camera spring, smooth cursor solver, and optional deferred webcam track reader.
pub(super) struct FrameEffectPipeline {
    baked: Option<BakedVideoBackdrop>,
    inner: Option<Pixels>,
    output: Option<Pixels>,
    camera: AutoZoomCamera,
    cursor_solver: SmoothCursorSolver,
    zoom: ZoomPlan,
    pointer_log: Option<PointerLog>,
    draw_cursor: bool,
    src_size: [u32; 2],
    webcam: Option<super::webcam_playback::Playback<WebcamOverlayTrack>>,
    smooth: bool,
    pip_shrink: bool,
    pip_edit: PipEdit,
}

impl FrameEffectPipeline {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        first_frame: Option<(&Pixels, [u32; 2])>,
        src_size: [u32; 2],
        effects: ExportEffects,
        plan: Option<&TimelinePlan>,
        pointer_log: Option<PointerLog>,
        webcam_track: Option<WebcamOverlayTrack>,
        align_even: bool,
        stop: &AtomicBool,
    ) -> io::Result<Self> {
        let ExportEffects {
            zoom,
            beautify,
            cursor_hidden,
            pip_shrink,
            pip_edit,
        } = effects;
        if stop.load(Ordering::Acquire)
            || crate::viewport::checked_image_bytes(src_size[0], src_size[1]).is_none()
        {
            return Err(io::Error::other("cancelled or invalid recording export"));
        }
        let needs_canvas = beautify.enabled || (align_even && src_size.iter().any(|v| v % 2 != 0));
        let baked = needs_canvas
            .then(|| BakedVideoBackdrop::bake(first_frame, src_size, beautify, align_even, stop))
            .transpose()?;
        let remapped_zoom = match plan {
            Some(p) => remap_zoom_plan(&zoom, p),
            _ => zoom,
        };
        let remapped_log = pointer_log.map(|l| match plan {
            Some(p) => l.remap_for_timeline(p),
            _ => l,
        });
        let webcam = webcam_track
            .map(|track| {
                super::webcam_playback::Playback::new(
                    track,
                    plan.map(TimelinePlan::piecewise_pieces).unwrap_or_default(),
                )
            })
            .transpose()?;
        let draw_cursor = cursor_hidden && remapped_log.is_some();
        Ok(Self {
            baked,
            inner: None,
            output: None,
            camera: AutoZoomCamera::new(),
            cursor_solver: SmoothCursorSolver::new(),
            zoom: remapped_zoom,
            pointer_log: remapped_log,
            draw_cursor,
            src_size,
            webcam,
            smooth: beautify.smooth_cursor,
            pip_shrink,
            pip_edit,
        })
    }

    pub(super) fn apply(
        &mut self,
        src: &Pixels,
        t_ms: u32,
        stop: &AtomicBool,
    ) -> io::Result<Pixels> {
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording export cancelled"));
        }
        let [sw, sh] = self.src_size;
        let cam = self.camera.step_to(&self.zoom, [sw, sh], t_ms);
        if src.len() != sw as usize * sh as usize * 4 {
            return Err(io::Error::other("invalid recording frame"));
        }
        let [_, _, vw, vh] = self.baked.as_ref().map_or([0, 0, sw, sh], |b| b.inner_rect);
        let resample = [vw, vh] != [sw, sh] || (!self.zoom.is_empty() && cam.zoom > 1.001);
        let plain = !resample && !self.draw_cursor;
        // The original compositor always makes the result opaque, even for BGRA
        // inputs with undefined alpha. Only share a frame when this is a no-op.
        if self.baked.is_none()
            && plain
            && self.webcam.is_none()
            && src.chunks_exact(4).all(|p| p[3] == 255)
        {
            if stop.load(Ordering::Acquire) {
                return Err(io::Error::other("recording export cancelled"));
            }
            return Ok(src.clone());
        }
        let inner_bytes = (vw as usize) * (vh as usize) * 4;
        let [ow, oh] = self.baked.as_ref().map_or([sw, sh], |b| b.out_size);
        let out = scratch(&mut self.output, ow as usize * oh as usize * 4)?;
        if self.baked.is_none() || !plain {
            let inner = if self.baked.is_none() {
                &mut *out
            } else {
                scratch(&mut self.inner, inner_bytes)?
            };
            if resample {
                crop_and_resample_bgra(src, [sw, sh], cam.crop, inner, [vw, vh]);
            } else {
                inner.copy_from_slice(src);
            }
            if self.draw_cursor {
                if let Some(log) = &self.pointer_log {
                    let cf = cursor_at(
                        &mut self.cursor_solver,
                        log,
                        t_ms,
                        cam.crop,
                        [sw, sh],
                        [vw, vh],
                        self.smooth,
                    );
                    composite_smooth_cursor(inner, vw, vh, 1.0, cf);
                }
            }
        }
        if let Some(baked) = &self.baked {
            let input = if plain {
                src
            } else {
                self.inner.as_ref().unwrap()
            };
            baked.compose_frame(input, out);
        } else {
            for p in out.chunks_exact_mut(4) {
                p[3] = 255;
            }
        }
        if let Some(reader) = &mut self.webcam {
            if let Some(frame) = reader.at(t_ms, stop)? {
                frame
                    .paint(
                        out,
                        [ow, oh],
                        [ow, oh],
                        if self.pip_shrink { cam.zoom } else { 1.0 },
                        self.pip_edit,
                    )
                    .ok_or_else(|| io::Error::other("invalid webcam composition"))?;
            }
        }
        if stop.load(Ordering::Acquire) {
            return Err(io::Error::other("recording export cancelled"));
        }
        Ok(self.output.as_ref().unwrap().clone())
    }
}

// The encoder can retain earlier frames. Never mutate a shared output buffer.
fn scratch(slot: &mut Option<Pixels>, n: usize) -> io::Result<&mut [u8]> {
    if slot.as_mut().and_then(Pixels::as_mut_unique).is_none() {
        let lease = pixels::reserve(n).ok_or_else(|| io::Error::other("export frame budget"))?;
        *slot = Some(Pixels::from_reserved(vec![0; n], lease));
    }
    Ok(slot.as_mut().unwrap().as_mut_unique().unwrap())
}

#[test]
fn record_export_passthrough_preserves_alpha_contract_and_retained_frames() {
    let stop = AtomicBool::new(false);
    let mut fx = FrameEffectPipeline::new(
        None,
        [2, 2],
        ExportEffects::default(),
        None,
        None,
        None,
        true,
        &stop,
    )
    .unwrap();
    let opaque: Pixels = [10, 20, 30, 255].repeat(4).into();
    assert!(fx.apply(&opaque, 0, &stop).unwrap().same_storage(&opaque));
    let retained = fx.apply(&[1, 2, 3, 0].repeat(4).into(), 1, &stop).unwrap();
    let next = fx
        .apply(&[4, 5, 6, 128].repeat(4).into(), 2, &stop)
        .unwrap();
    assert_eq!(&retained[..], &[1, 2, 3, 255].repeat(4));
    assert_eq!(&next[..], &[4, 5, 6, 255].repeat(4));
    drop(next);
    let ptr = fx.output.as_ref().unwrap().as_ptr();
    assert_eq!(
        fx.apply(&[7, 8, 9, 0].repeat(4).into(), 3, &stop)
            .unwrap()
            .as_ptr(),
        ptr
    );
}
