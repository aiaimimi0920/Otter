//! Post-disposal checkpoints plus an adaptive returned window, all charged to the same pin.
use crate::{
    anim_container_sniff::AnimFormat,
    anim_disk_checkpoints::{DiskPoints, Point},
    anim_encoded::Encoded,
    anim_sequence::{
        check_cancel, frame_bytes, invalid, Decoder, Frame, RasterBudget, PIXEL_LIMIT,
    },
};
use std::io;

#[cfg(test)]
thread_local! {
    pub(crate) static TRACE: std::cell::RefCell<Option<Vec<usize>>> = const { std::cell::RefCell::new(None) };
}
#[cfg(test)]
pub(crate) fn trace(index: usize) {
    TRACE.with_borrow_mut(|trace| {
        if let Some(trace) = trace {
            trace.push(index);
        }
    });
}

pub(crate) enum Source {
    Apng(crate::anim_apng_index::Index),
    Webp(crate::anim_webp_admission::Cost),
    #[cfg(windows)]
    Gif(crate::anim_gif_index::Index),
}

impl Source {
    pub fn new(format: AnimFormat, bytes: &Encoded, stop: &dyn Fn() -> bool) -> io::Result<Self> {
        Ok(match format {
            AnimFormat::Apng => Self::Apng(crate::anim_apng_index::Index::new(bytes, stop)?),
            AnimFormat::Webp => Self::Webp(crate::anim_webp_admission::validate(bytes, stop)?),
            #[cfg(windows)]
            AnimFormat::Gif => Self::Gif(crate::anim_gif_index::Index::new(bytes, stop)?),
            #[cfg(not(windows))]
            AnimFormat::Gif => return Err(invalid("GIF animation requires Windows")),
        })
    }

    pub fn decoder<'a>(
        &'a self,
        bytes: &'a Encoded,
        budget: &'a RasterBudget,
    ) -> io::Result<Box<dyn Decoder + 'a>> {
        Ok(match self {
            Self::Apng(index) => Box::new(crate::anim_decode_apng_webp::Apng::new(
                bytes, index, budget,
            )?),
            Self::Webp(index) => {
                Box::new(crate::anim_decode_webp::Webp::new(bytes, index, budget)?)
            }
            #[cfg(windows)]
            Self::Gif(index) => Box::new(crate::anim_decode_gif::Gif::new(bytes, index, budget)?),
        })
    }
}

pub(crate) enum Store {
    Direct(Vec<Frame>),
    Checkpointed {
        first: Frame,
        points: Vec<Point>,
        disk: Option<DiskPoints>,
        interval: usize,
        capacity: usize,
    },
}

impl Store {
    pub fn build(
        reader: &mut dyn Decoder,
        budget: &RasterBudget,
        direct: usize,
        disk: bool,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Self> {
        let bytes = frame_bytes(reader.size())?;
        let count = reader.count();
        let free = PIXEL_LIMIT.saturating_sub(budget.used());
        if count <= direct.min(free) / bytes {
            let mut frames = Vec::with_capacity(count);
            for _ in 0..count {
                frames.push(
                    next(reader, true, stop)?.ok_or_else(|| invalid("Missing animation frame"))?,
                );
            }
            return Ok(Self::Direct(frames));
        }
        // A tight disk window trades the optional stale-display slot for a
        // rolling cursor; actual external leases can still narrow replay.
        let tail = usize::from(disk);
        let slots = (free / bytes)
            .saturating_sub(4 + tail)
            .min((48 << 20) / bytes);
        if free / bytes < 4 || (!disk && count > 16 && slots == 0) {
            return Err(invalid(
                "Animation has no budget for a recoverable checkpoint",
            ));
        }
        let interval = count.div_ceil(slots + 1).max(16);
        let npoints = (count - 1) / interval;
        let capacity = (free / bytes)
            .saturating_sub(npoints + 3 + tail)
            .clamp(1, 16);
        let first =
            next(reader, true, stop)?.ok_or_else(|| invalid("Missing initial animation frame"))?;
        if disk {
            return Ok(Self::Checkpointed {
                first,
                points: Vec::new(),
                disk: Some(DiskPoints::new(Point::capture(1, reader, budget)?, npoints)),
                interval,
                capacity,
            });
        }
        let mut points = Vec::with_capacity(npoints);
        for i in 1..count {
            check_cancel(stop)?;
            next(reader, false, stop)?;
            let next = i + 1;
            if next < count && next % interval == 0 {
                points.push(Point::capture(next, reader, budget)?);
            }
        }
        Ok(Self::Checkpointed {
            first,
            points,
            disk: None,
            interval,
            capacity,
        })
    }

    pub fn frame(&self, index: usize) -> Option<Frame> {
        match self {
            Self::Direct(frames) => frames.get(index).cloned(),
            Self::Checkpointed { first, .. } => (index == 0).then(|| first.clone()),
        }
    }

    pub fn replay(
        &self,
        decoder: &mut dyn Decoder,
        budget: &RasterBudget,
        index: usize,
        backwards: bool,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Vec<(usize, Frame)>> {
        check_cancel(stop)?;
        let Self::Checkpointed {
            points,
            disk,
            capacity,
            interval,
            ..
        } = self
        else {
            return Err(invalid("Animation frame index is out of bounds"));
        };
        let bytes = frame_bytes(decoder.size())?;
        // External Pixels clones retain the owner lease; reduce rather than bypass it.
        let capacity = (*capacity).min(PIXEL_LIMIT.saturating_sub(budget.used()) / bytes);
        if capacity == 0 {
            return Err(io::Error::other("Animation replay raster budget exhausted"));
        }
        let start = if backwards {
            index.saturating_sub(capacity - 1)
        } else {
            index
        };
        let end = (start + capacity).min(decoder.count());
        let checkpoint = points.iter().rev().find(|p| p.next <= start);
        let from = if let Some(disk) = disk {
            let restored = disk.restore(start, decoder);
            decoder.skip_independent(restored, start)
        } else if let Some(point) = checkpoint {
            decoder.restore(point.next, &point.canvas);
            point.next
        } else {
            0
        };
        let mut frames = Vec::with_capacity(end - start);
        for i in from..end {
            if let Some(frame) = next(decoder, i >= start, stop)? {
                frames.push((i, frame));
            }
            if let Some(disk) = disk {
                if i + 1 < decoder.count() && (i + 1) % interval == 0 {
                    disk.mark(i + 1, decoder, budget);
                }
            }
        }
        check_cancel(stop)?;
        if let Some(disk) = disk {
            disk.advance(end, decoder);
        }
        Ok(frames)
    }

    pub fn plan(&self) -> Option<(usize, usize, usize)> {
        match self {
            Self::Direct(_) => None,
            Self::Checkpointed {
                interval,
                capacity,
                points,
                disk,
                ..
            } => Some((
                *interval,
                *capacity,
                disk.as_ref().map_or(points.len(), DiskPoints::len),
            )),
        }
    }
}

fn next(
    reader: &mut dyn Decoder,
    keep: bool,
    stop: &dyn Fn() -> bool,
) -> io::Result<Option<Frame>> {
    let result = reader.next(keep, stop);
    if result.is_err() {
        check_cancel(stop)?;
    }
    result
}
