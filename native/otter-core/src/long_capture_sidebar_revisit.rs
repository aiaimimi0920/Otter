//! Recheck a dock when a lateral crop pan is followed by reverse wheel steps.
use super::super::lines;
use super::{AtomicBool, Error, Repeat, SpatialFrame, StickyMask, Tail};

pub(super) fn after_turn(
    frames: &[SpatialFrame],
    mask: &StickyMask,
    tails: &[Option<Tail>],
    repeats: &mut [Option<Repeat>],
    cancel: &AtomicBool,
) -> Result<(), Error> {
    if repeats.is_empty() {
        return Ok(());
    }
    let same_view = |i: usize| std::ptr::eq(mask.geometry(i - 1), mask.geometry(i));
    let at = |i| mask.sidebars.get(i).copied().flatten();
    for turn in 2..frames.len().saturating_sub(1) {
        let crop = &frames[turn];
        if same_view(turn) || !same_view(turn + 1) || frames[turn + 1].y >= crop.y {
            continue;
        }
        // Trace only consecutive physical steps back to a stationary pair.
        // A later wheel sample may have reclassified the turn itself as a
        // new fixed source; it must not supply its own evidence.
        let mut base = turn - 1;
        while base > 0 && !same_view(base) {
            base -= 1;
        }
        let old = &frames[base];
        if base == 0 || old.x == crop.x {
            continue;
        }
        let Some(side) = at(base).filter(|s| at(base - 1) == Some(*s)) else {
            continue;
        };
        let Some((src, dst)) = side.column.overlap(old, crop) else {
            continue;
        };
        let source = repeats[base]
            .as_ref()
            .and_then(|r| r.source)
            .unwrap_or(side.source);
        let tail = tails
            .get(source)
            .copied()
            .flatten()
            .filter(|t| t.base == base);
        // Wheel motion changes the world row, not the screen row. Freeze
        // the physical offset at the turn, including any prior downward pan.
        let shift = crop.y - old.y;
        let h = i64::from(old.frame.height);
        let bands = mask.geometry(base).bands;
        let bounds = i64::from(bands.top)..h - i64::from(bands.bottom);
        for i in turn..frames.len() {
            let frame = &frames[i];
            if frame.x != crop.x
                || (i != turn && !same_view(i))
                || frame.y - shift <= side.origin + 3
            {
                break;
            }
            if repeats[i].is_some() {
                continue;
            }
            let view = mask.geometry(i).bands;
            let rows = frame.y + i64::from(view.top)..frame.y + h - i64::from(view.bottom);
            repeats[i] = lines::matching_runs(frame, dst, rows, cancel, |run| {
                [old, &frames[base - 1]].into_iter().any(|witness| {
                    [shift, shift - 1, shift + 1].into_iter().any(|delta| {
                        lines::supported(dst, &frame.frame, run.clone(), delta, |y| {
                            if bounds.contains(&y) {
                                Some(src.row(&witness.frame, y as u32))
                            } else {
                                let (f, local) = tail?.row(frames, y)?;
                                Some(src.row(f, local))
                            }
                        })
                    })
                })
            })?;
        }
    }
    Ok(())
}
