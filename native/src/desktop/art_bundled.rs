//! First-party Art definitions are compiled into Otter. This closed registry
//! cannot import a path, impersonate a Loom issuer, or execute a catalog string.
use super::{
    document_state::new_unit_id, image::Image, loom_output_batch::Batch, loom_result_state::Results,
};
use crate::{
    graph_requests::Request,
    image_diff::{self, Alignment, Frame},
    image_stitch::Flat,
};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::{Error, Result};
use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, E_NOTIMPL, E_OUTOFMEMORY};

pub(super) const COMPARE: &str = "otter.bundled.pixel-compare.v1";
pub(super) struct Definition {
    pub id: &'static str,
    pub inputs: [&'static str; 2],
    pub output: &'static str,
    run: fn(&Flat, &Flat, &AtomicBool) -> Result<Image>,
}
static REGISTERED: &[Definition] = &[Definition {
    id: COMPARE,
    inputs: ["before", "after"],
    output: "output_image",
    run: compare,
}];
pub(super) fn resolve(id: &str) -> Result<&'static Definition> {
    REGISTERED
        .iter()
        .find(|d| d.id == id)
        .ok_or_else(|| Error::new(E_NOTIMPL, crate::ui_text::text("compare-node-unavailable")))
}
fn compare(a: &Flat, b: &Flat, cancel: &AtomicBool) -> Result<Image> {
    fn frame(f: &Flat) -> Result<Frame<'_>> {
        Frame::new([f.width, f.height], &f.pixels).map_err(|_| Error::from(E_INVALIDARG))
    }
    let heat = image_diff::compare(frame(a)?, frame(b)?, Alignment::TopLeft, 0, || {
        cancel.load(Ordering::Acquire)
    })
    .map_err(|e| {
        Error::from(match e {
            image_diff::Failure::Invalid => E_INVALIDARG,
            image_diff::Failure::Budget => E_OUTOFMEMORY,
            image_diff::Failure::Cancelled => E_ABORT,
        })
    })?;
    Ok(Image {
        width: heat.size[0],
        height: heat.size[1],
        pixels: heat.pixels,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn registered_comparison_owns_directional_formal_output_and_refuses_other_ids() {
        let node = resolve(COMPARE).unwrap();
        assert!(resolve("vendor/pixel-compare").is_err());
        assert_eq!(node.output, "output_image");
        let black = Flat {
            width: 1,
            height: 1,
            pixels: vec![0, 0, 0, 255].into(),
        };
        let white = Flat {
            width: 1,
            height: 1,
            pixels: vec![255; 4].into(),
        };
        let stop = AtomicBool::new(false);
        for (a, b, expected) in [
            (&black, &black, [0, 0, 0, 128]),
            (&black, &white, [255, 255, 0, 255]),
            (&white, &black, [255, 0, 255, 255]),
        ] {
            let output = node.dispatch([("before", a), ("after", b)], &stop).unwrap();
            assert_eq!(&output.pixels[..], &expected);
        }
        assert!(node
            .dispatch([("after", &white), ("before", &black)], &stop)
            .is_err());
        stop.store(true, Ordering::Release);
        assert!(node
            .dispatch([("before", &white), ("after", &black)], &stop)
            .is_err());
    }
}
impl Definition {
    /// Same request/commit boundary and formal output port as other local Art;
    /// intermediate images are never interpreted as a successful result.
    pub(super) fn dispatch(&self, inputs: [(&str, &Flat); 2], cancel: &AtomicBool) -> Result<Flat> {
        let [(left, a), (right, b)] = inputs;
        if [left, right] != self.inputs {
            return Err(E_INVALIDARG.into());
        }
        let mut results = Results::new(new_unit_id()?);
        let request = Request {
            id: new_unit_id()?,
            generation: 1,
        };
        results.begin(request.clone());
        let image = (self.run)(a, b, cancel)?;
        let batch = Batch::local_image(image.into()).map_err(|_| Error::from(E_OUTOFMEMORY))?;
        if cancel.load(Ordering::Acquire) {
            return Err(E_ABORT.into());
        }
        results
            .finish(&request, batch)
            .map_err(|_| Error::from(E_FAIL))?;
        let result = results
            .image_source(self.output)
            .ok_or_else(|| Error::from(E_FAIL))?;
        Ok(Flat {
            width: result.image.width,
            height: result.image.height,
            pixels: result.image.pixels.clone(),
        })
    }
}
