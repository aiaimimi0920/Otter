//! Decode indexed ANMF rectangles independently; canvas and disposal are checkpointable.
use crate::{
    anim_composite::{over, pbgra, present},
    anim_encoded::Encoded,
    anim_frame_stream::Stream,
    anim_sequence::{check_cancel, frame_bytes, Decoder, Frame, RasterBudget},
    anim_webp_admission::Cost,
};
use otter_core::{byte_budget::Lease, pixels::Pixels};
use std::io;

pub(crate) struct Webp<'a> {
    input: &'a Encoded,
    source: &'a Cost,
    canvas: Pixels,
    budget: &'a RasterBudget,
    index: usize,
    _scratch: (Lease, Lease),
}

impl<'a> Webp<'a> {
    pub fn new(input: &'a Encoded, source: &'a Cost, budget: &'a RasterBudget) -> io::Result<Self> {
        // Include the decoded rectangle, lossless transforms / lossy partitions and codec slack.
        // The library's memory limit alone does not account for these allocations.
        let scratch = budget.scratch(source.work + (512 << 10))?;
        let canvas = budget.raster(frame_bytes(source.size)?, |out| {
            for pixel in out.chunks_exact_mut(4) {
                pixel.copy_from_slice(&source.background);
            }
            Ok(())
        })?;
        Ok(Self {
            input,
            source,
            canvas,
            budget,
            index: 0,
            _scratch: scratch,
        })
    }
}

impl Decoder for Webp<'_> {
    fn size(&self) -> [u32; 2] {
        self.source.size
    }
    fn count(&self) -> usize {
        self.source.frames.len()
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
            f.replace && f.area.size == self.source.size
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
        let mut reader = image_webp::WebPDecoder::new(Stream::webp(
            self.input,
            info.data.clone(),
            info.area.size,
            stop,
        )?)
        .map_err(io::Error::other)?;
        reader.set_memory_limit(self.source.work + (512 << 10));
        if reader.dimensions() != (info.area.size[0], info.area.size[1]) {
            return Err(crate::anim_sequence::invalid(
                "Inconsistent WebP frame raster",
            ));
        }
        // Charged by _scratch before the third-party decoder or output allocation.
        let stride = if reader.has_alpha() { 4 } else { 3 };
        let mut rectangle = vec![0; (info.area.size[0] * info.area.size[1]) as usize * stride];
        reader
            .read_image(&mut rectangle)
            .map_err(io::Error::other)?;
        check_cancel(stop)?;
        let pixels = present(self.budget, &mut self.canvas, keep, false, &mut |out| {
            let canvas = out.expect("non-previous frame");
            for (y, row) in rectangle
                .chunks_exact(info.area.size[0] as usize * stride)
                .enumerate()
            {
                check_cancel(stop)?;
                for (dst, sample) in canvas[info.area.row(y)]
                    .chunks_exact_mut(4)
                    .zip(row.chunks_exact(stride))
                {
                    let src = pbgra(&[
                        sample[0],
                        sample[1],
                        sample[2],
                        if stride == 4 { sample[3] } else { 255 },
                    ]);
                    if info.replace {
                        dst.copy_from_slice(&src);
                    } else {
                        over(dst, &src);
                    }
                }
            }
            Ok(())
        })?;
        if info.dispose {
            info.area
                .fill(self.canvas.as_mut_unique().unwrap(), self.source.background);
        }
        self.index += 1;
        Ok(pixels.map(|pixels| Frame {
            pixels,
            delay_ms: info.delay_ms,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn anim_webp_static_rectangle_adapter_preserves_partial_alpha() {
        let mut encoded = Vec::new();
        image_webp::WebPEncoder::new(&mut encoded)
            .encode(&[10, 20, 30, 128], 1, 1, image_webp::ColorType::Rgba8)
            .unwrap();
        let end = encoded.len() as u64;
        let source = Encoded::Memory(encoded.into());
        let mut decoder = image_webp::WebPDecoder::new(
            Stream::webp(&source, 12..end, [1, 1], &|| false).unwrap(),
        )
        .unwrap();
        let mut rgba = [0; 4];
        decoder.read_image(&mut rgba).unwrap();
        assert_eq!(rgba, [10, 20, 30, 128]);
        assert_eq!(pbgra(&rgba), [15, 10, 5, 128]);
    }
}
