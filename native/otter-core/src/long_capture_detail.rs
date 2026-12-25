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
