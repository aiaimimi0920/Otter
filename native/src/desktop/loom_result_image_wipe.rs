//! Native compare reads only the two actual image ports of one successful execution.
use super::{Batch, Image, OutputStamp, Results, Status};
use crate::desktop::{configuration_stamp::Stamp, State};

pub(in crate::desktop) struct Plan {
    ports: [String; 2],
    configuration: Stamp,
}

pub(in crate::desktop) struct Prepared {
    frames: [Image; 2],
    configuration: Stamp,
}

pub(super) struct Bound {
    prepared: Prepared,
    output: OutputStamp,
}

impl Plan {
    pub(in crate::desktop) fn capture(state: &State) -> Option<Self> {
        let ports = {
            let selected = state.selected_art.borrow();
            let selected = selected.as_ref()?;
            let capability = selected
                .catalog
                .handshake
                .arts()
                .iter()
                .filter_map(crate::loom_capability::Capability::new)
                .find(|capability| capability.id == selected.parameters.art_id())?;
            capability.image_wipe_outputs()?.map(str::to_owned)
        };
        Some(Self {
            ports,
            configuration: Stamp::capture(state),
        })
    }

    pub(in crate::desktop) fn prepare(self, batch: &Batch) -> Option<Prepared> {
        // Check before Results merges existing outputs and synthesizes its standard display aliases.
        // Image clones share their budgeted pixel owners; no extra decoding or pixel copies.
        let find = |name| {
            batch
                .ports()
                .iter()
                .find(|port| &port.name == name)?
                .value
                .image()
                .cloned()
        };
        Some(Prepared {
            frames: [find(&self.ports[0])?, find(&self.ports[1])?],
            configuration: self.configuration,
        })
    }
}

impl Results {
    pub(in crate::desktop) fn bind_image_wipe(&mut self, prepared: Option<Prepared>) {
        self.image_wipe = prepared.map(|prepared| Bound {
            prepared,
            output: self.output_stamp(),
        });
    }

    pub(in crate::desktop) fn image_wipe_stamp(&self, state: &State) -> Option<OutputStamp> {
        let bound = self.image_wipe.as_ref()?;
        (self.status() == Status::Completed
            && bound.output.matches(self)
            && bound.prepared.configuration.matches(state))
        .then(|| bound.output.clone())
    }

    pub(in crate::desktop) fn image_wipe_frames(
        &self,
        state: &State,
        expected: &OutputStamp,
    ) -> Option<[Image; 2]> {
        self.image_wipe_stamp(state)?;
        if !expected.matches(self) {
            return None;
        }
        Some(self.image_wipe.as_ref()?.prepared.frames.clone())
    }
}
