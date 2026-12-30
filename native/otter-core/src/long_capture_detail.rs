//! Optional high-resolution display layer. Never use its viewport-local
//! exposure counts for recording, recovery or export.
use super::*;
use crate::long_capture::panoramic_compose::{PreviewDetail, PreviewZoom, ZoomWindow};

impl PanoramicSession {
    pub(in crate::long_capture) fn preview_detail(
        &mut self,
        zoom: Option<PreviewZoom>,
        cancel: &AtomicBool,
    ) -> Result<PanoramicMinimap, Error> {
        let mut map = self.preview_minimap(cancel)?;
        if let Some(request) = zoom {
            let window = request.window(&map);
            // A tight pixel budget must not turn a preview adjustment into
            // a failed capture. The bounded overview remains available.
            map.detail = match self.sample_detail(&map, window, cancel) {
                Ok(detail) => Some(detail),
                Err(Error::Budget) => None,
                Err(e) => return Err(e),
            };
        }
        Ok(map)
    }

    fn sample_detail(
        &self,
        mm: &PanoramicMinimap,
        window: ZoomWindow,
        cancel: &AtomicBool,
    ) -> Result<PreviewDetail, Error> {
        let count = window.size[0] as usize * window.size[1] as usize;
        if count > 9 * 1024 * 1024 {
            return Err(Error::Budget);
        }
        let mut lease = crate::pixels::reserve(count * 4).ok_or(Error::Budget)?;
        let mut data = Vec::new();
        data.try_reserve_exact(count * 4)
            .map_err(|_| Error::Budget)?;
        if !lease.grow_to(data.capacity()) {
            return Err(Error::Budget);
        }
        data.resize(count * 4, 0);
        let (w, h) = mm.envelope_size;
        let _grid = crate::pixels::reserve(data.len() / 4).ok_or(Error::Budget)?;
        crate::long_capture::panoramic_compose::minimap::sample_rows(
            &self.frames,
            self.sticky_mask(),
            self.sticky_enabled.then_some(&self.snapshots),
            (mm.image.x, mm.image.y, w, h),
            window,
            &mut data,
            cancel,
        )?;
        Ok(PreviewDetail {
            window,
            pixels: crate::pixels::Pixels::from_reserved(data, lease),
        })
    }
}

impl PanoramicSession {
    pub fn crop_mode(&self) -> PanoramicCropMode {
        self.crop_mode
    }
    pub fn set_crop_mode(&mut self, crop_mode: PanoramicCropMode) {
        self.crop_mode = crop_mode;
    }
    pub fn set_manual_trim(&mut self, trim: crate::long_capture::ManualTrim) {
        self.trim = trim;
    }
    pub fn raster(
        &self,
        cancel: &AtomicBool,
    ) -> Result<crate::long_capture::panoramic_compose::Raster<'_>, Error> {
        let mut plan = crate::long_capture::panoramic_compose::Raster::trimmed(
            &self.frames,
            self.sticky_mask(),
            self.crop_mode,
            self.trim,
            cancel,
        )?;
        plan.snapshots = self.sticky_enabled.then_some(&self.snapshots);
        let (w, h) = plan.dimensions();
        self.output.check(w, h)?;
        Ok(plan)
    }

    pub fn compose(&self, cancel: &AtomicBool) -> Result<SpatialComposite, Error> {
        self.raster(cancel)?
            .compose_with_missing(cancel)
            .map(|r| r.0)
    }

    pub fn preview_minimap(&mut self, cancel: &AtomicBool) -> Result<PanoramicMinimap, Error> {
        let (w, h) = self.frames[0].frame.dimensions();
        let active_vp = (self.cursor.0, self.cursor.1, w, h);
        let mut mm = render_preview(
            &self.frames,
            self.sticky_mask(),
            active_vp,
            self.loop_closed_last,
            self.sticky_enabled.then_some(&self.snapshots),
            cancel,
        )?;
        mm.frame_count = self.accepted;
        self.last_coverage_pct = mm.coverage_pct;
        self.envelope_size = mm.envelope_size;
        Ok(mm)
    }
}
