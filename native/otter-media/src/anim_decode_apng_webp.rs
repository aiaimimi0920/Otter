//! Decode an indexed PNG frame into a resumable premultiplied canvas.
use crate::{
    anim_apng_index::Index,
    anim_composite::{over, pbgra, present, scanlines},
    anim_encoded::Encoded,
    anim_sequence::{check_cancel, frame_bytes, invalid, Decoder, Frame, RasterBudget},
};
use otter_core::{byte_budget::Lease, pixels::Pixels};
use std::io;

const PNG_SCRATCH: usize = 512 << 10;

pub(crate) struct Apng<'a> {
    input: &'a Encoded,
    source: &'a Index,
    canvas: Pixels,
    budget: &'a RasterBudget,
    size: [u32; 2],
    count: usize,
    index: usize,
    _scratch: (Lease, Lease),
}

impl<'a> Apng<'a> {
    pub fn new(
        input: &'a Encoded,
        source: &'a Index,
        budget: &'a RasterBudget,
    ) -> io::Result<Self> {
        let scratch = budget.scratch(PNG_SCRATCH)?;
        let size = source.size;
        let bytes = frame_bytes(size)?;
        let count = source.frames.len();
        let canvas = budget.raster(bytes, |_| Ok(()))?;
        Ok(Self {
            input,
            source,
            canvas,
            budget,
            size,
            count,
            index: 0,
            _scratch: scratch,
        })
    }
}

impl Decoder for Apng<'_> {
    fn size(&self) -> [u32; 2] {
        self.size
    }
    fn count(&self) -> usize {
        self.count
    }
    fn canvas(&self) -> &Pixels {
        &self.canvas
    }
    fn restore(&mut self, index: usize, canvas: &Pixels) {
        self.canvas.as_mut_unique().unwrap().copy_from_slice(canvas);
        self.index = index;
    }
    fn skip_independent(&mut self, from: usize, start: usize) -> usize {
        if let Some(i) = (from..=start).rev().find(|&i| {
            let f = &self.source.frames[i];
            !f.over && f.dispose != 2 && f.area.size == self.size
        }) {
            self.index = i;
        }
        self.index
    }
    fn next(&mut self, keep: bool, stop: &dyn Fn() -> bool) -> io::Result<Option<Frame>> {
        check_cancel(stop)?;
        #[cfg(test)]
        crate::anim_frame_store::trace(self.index);
        let info = &self.source.frames[self.index];
        let area = info.area;
        let mut decoder = png::Decoder::new_with_limits(
            self.source.stream(self.input, self.index, stop),
            png::Limits { bytes: PNG_SCRATCH },
        );
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(io::Error::other)?;
        if [reader.info().width, reader.info().height] != area.size {
            return Err(invalid("Inconsistent APNG frame raster"));
        }
        let kind = reader.output_color_type().0;
        let previous = info.dispose == 2;
        let interlaced = reader.info().interlaced;
        let pixels = present(
            self.budget,
            &mut self.canvas,
            keep,
            previous,
            &mut |mut out| {
                let mut rows = scanlines(area.size, interlaced);
                while let Some(row) = reader.next_interlaced_row().map_err(io::Error::other)? {
                    check_cancel(stop)?;
                    let (y, x, dx) = rows.next().ok_or_else(|| invalid("Unexpected APNG row"))?;
                    if let Some(canvas) = out.as_deref_mut() {
                        let line = &mut canvas[area.row(y)];
                        for (i, sample) in row.data().chunks_exact(kind.samples()).enumerate() {
                            let src = match kind {
                                png::ColorType::Grayscale => [sample[0], sample[0], sample[0], 255],
                                png::ColorType::GrayscaleAlpha => {
                                    [sample[0], sample[0], sample[0], sample[1]]
                                }
                                png::ColorType::Rgb => [sample[0], sample[1], sample[2], 255],
                                png::ColorType::Rgba => {
                                    [sample[0], sample[1], sample[2], sample[3]]
                                }
                                png::ColorType::Indexed => {
                                    return Err(invalid("Unexpanded APNG palette"))
                                }
                            };
                            let off = (x + i * dx) * 4;
                            let dst = &mut line[off..off + 4];
                            let src = pbgra(&src);
                            if info.over {
                                over(dst, &src);
                            } else {
                                dst.copy_from_slice(&src);
                            }
                        }
                    }
                }
                if rows.next().is_some() {
                    return Err(invalid("Truncated APNG image rows"));
                }
                Ok(())
            },
        )?;
        reader.finish().map_err(io::Error::other)?;
        if info.dispose == 1 {
            area.fill(self.canvas.as_mut_unique().unwrap(), [0; 4]);
        }
        self.index += 1;
        let delay_ms = info.delay_ms;
        Ok(pixels.map(|pixels| Frame { pixels, delay_ms }))
    }
}
