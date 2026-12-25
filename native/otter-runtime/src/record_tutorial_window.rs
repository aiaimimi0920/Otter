//! Unscaled tutorial frames. Reuse the recording pool, not its video canvas or fit transform.
use super::{failed, stream::PersistentWgc, window_stream, Target};
use crate::{
    capture_color::SdrFrame,
    capture_readback::{self, Region},
};
use std::{io, sync::atomic::AtomicBool};
use windows::{
    Graphics::SizeInt32,
    Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetWindowRect},
};

pub struct Window {
    target: Target,
    stream: PersistentWgc,
}

fn size(rect: RECT) -> Option<(u32, u32)> {
    let w = u32::try_from(rect.right.checked_sub(rect.left)?).ok()?;
    let h = u32::try_from(rect.bottom.checked_sub(rect.top)?).ok()?;
    (w != 0 && h != 0).then_some((w, h))
}

// WGC may include invisible resize borders. Never stretch a resize-transition frame
// into the new window bounds: that would move the click relative to the control.
fn area(visible: RECT, outer: RECT, content: SizeInt32) -> Option<Region> {
    let (width, height) = size(visible)?;
    let actual = (
        u32::try_from(content.Width).ok()?,
        u32::try_from(content.Height).ok()?,
    );
    let (left, top) = if actual == (width, height) {
        (0, 0)
    } else if actual == size(outer)?
        && visible.right <= outer.right
        && visible.bottom <= outer.bottom
    {
        (
            u32::try_from(visible.left.checked_sub(outer.left)?).ok()?,
            u32::try_from(visible.top.checked_sub(outer.top)?).ok()?,
        )
    } else {
        return None;
    };
    Some(Region {
        left,
        top,
        width,
        height,
    })
}

impl Window {
    pub fn open(target: &Target) -> io::Result<Self> {
        target.validate().map_err(failed)?;
        let stream = window_stream(target.hwnd(), true)?;
        target.validate().map_err(failed)?;
        Ok(Self {
            target: target.clone(),
            stream,
        })
    }

    /// None means a healthy but stationary pool. The caller owns the last image and
    /// must discard it on any error, scope change, pause or geometry change.
    pub fn poll(&mut self, visible: RECT, cancel: &AtomicBool) -> io::Result<Option<SdrFrame>> {
        self.target.validate().map_err(failed)?;
        let frame = self.stream.take_latest(false, cancel)?;
        self.stream.validate_delivery()?;
        let Some(frame) = frame else { return Ok(None) };
        let mut outer = RECT::default();
        unsafe { GetWindowRect(self.target.hwnd(), &mut outer) }.map_err(failed)?;
        let image = self.stream.read_frame(&frame, |ctx, texture, content| {
            let crop =
                area(visible, outer, content).ok_or_else(|| failed("tutorial bounds changed"))?;
            unsafe { capture_readback::sdr::window_pbgra(ctx, texture, crop, cancel) }
                .map_err(failed)
        })?;
        drop(frame);
        self.stream.validate_delivery()?;
        self.target.validate().map_err(failed)?;
        Ok(Some(image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tutorial_window_preserves_visible_origin_and_rejects_resized_content() {
        let visible = RECT {
            left: -700,
            top: 24,
            right: -100,
            bottom: 424,
        };
        let outer = RECT {
            left: -708,
            top: 20,
            right: -92,
            bottom: 432,
        };
        for (name, w, h, expected) in [
            ("visible", 600, 400, Some((0, 0, 600, 400))),
            ("resize borders", 616, 412, Some((8, 4, 600, 400))),
            ("stale", 616, 411, None),
            ("minimized", 0, 0, None),
            ("invalid", -1, 400, None),
        ] {
            assert_eq!(
                area(
                    visible,
                    outer,
                    SizeInt32 {
                        Width: w,
                        Height: h
                    }
                )
                .map(|r| (r.left, r.top, r.width, r.height)),
                expected,
                "{name}"
            );
        }
        assert!(area(
            RECT {
                left: -720,
                ..visible
            },
            outer,
            SizeInt32 {
                Width: 616,
                Height: 412
            }
        )
        .is_none());
    }
}
