//! Native compare binds exactly one successful execution, independently of its formal output.
use super::{Batch, Image, OutputStamp, Results, Status};
use crate::desktop::{configuration_stamp::Stamp, State};

pub(in crate::desktop) struct Plan {
    legacy_outputs: Option<[String; 2]>,
    configuration: Stamp,
}

fn with_capability<T>(
    state: &State,
    read: impl FnOnce(crate::loom_capability::Capability<'_>) -> Option<T>,
) -> Option<T> {
    let selected = state.selected_art.borrow();
    let selected = selected.as_ref()?;
    let capability = selected
        .catalog
        .handshake
        .arts()
        .iter()
        .filter_map(crate::loom_capability::Capability::new)
        .find(|capability| capability.id == selected.parameters.art_id())?;
    read(capability)
}

pub(in crate::desktop) fn input_ports(state: &State) -> Option<[String; 2]> {
    with_capability(state, |capability| {
        Some(capability.image_wipe_inputs()?.map(str::to_owned))
    })
}

pub(in crate::desktop) struct Prepared {
    frames: [Image; 2],
    configuration: Stamp,
}

pub(super) struct Bound {
    prepared: Prepared,
    output: OutputStamp,
    inputs: Vec<crate::workspace::Link>,
}

impl Plan {
    pub(in crate::desktop) fn capture(state: &State) -> Option<Self> {
        let legacy_outputs = with_capability(state, |capability| {
            capability.image_wipe().then(|| {
                capability
                    .image_wipe_outputs()
                    .map(|ports| ports.map(str::to_owned))
            })
        })?;
        Some(Self {
            legacy_outputs,
            configuration: Stamp::capture(state),
        })
    }

    pub(in crate::desktop) fn prepare(
        self,
        batch: &Batch,
        inputs: Option<[Image; 2]>,
    ) -> Option<Prepared> {
        let frames = if let Some(ports) = self.legacy_outputs {
            // Legacy packages have no input snapshot; only use fresh outputs of this batch.
            let find = |name| {
                batch
                    .ports()
                    .iter()
                    .find(|port| &port.name == name)?
                    .value
                    .image()
                    .cloned()
            };
            [find(&ports[0])?, find(&ports[1])?]
        } else {
            inputs?
        };
        Some(Prepared {
            frames,
            configuration: self.configuration,
        })
    }
}

impl Results {
    pub(in crate::desktop) fn bind_image_wipe(
        &mut self,
        prepared: Option<Prepared>,
        links: &[crate::workspace::Link],
    ) {
        self.image_wipe = prepared.map(|prepared| Bound {
            prepared,
            output: self.output_stamp(),
            inputs: links
                .iter()
                .filter(|link| link.to_unit == self.unit)
                .cloned()
                .collect(),
        });
    }

    pub(in crate::desktop) fn retire_rewired_wipe(&mut self, links: &[crate::workspace::Link]) {
        if self.image_wipe.as_ref().is_some_and(|bound| {
            !bound
                .inputs
                .iter()
                .eq(links.iter().filter(|link| link.to_unit == self.unit))
        }) {
            self.image_wipe = None;
        }
    }

    fn current_wipe(&self, state: &State) -> Option<&Bound> {
        let bound = self.image_wipe.as_ref()?;
        (self.status() == Status::Completed
            && bound.output.matches(self)
            && bound.prepared.configuration.matches(state))
        .then_some(bound)
    }

    pub(in crate::desktop) fn image_wipe_stamp(&self, state: &State) -> Option<OutputStamp> {
        Some(self.current_wipe(state)?.output.clone())
    }

    pub(in crate::desktop) fn current_wipe_frames(&self, state: &State) -> Option<&[Image; 2]> {
        Some(&self.current_wipe(state)?.prepared.frames)
    }

    #[cfg(test)]
    pub(in crate::desktop) fn image_wipe_frames(
        &self,
        state: &State,
        expected: &OutputStamp,
    ) -> Option<[Image; 2]> {
        if !expected.matches(self) {
            return None;
        }
        self.current_wipe_frames(state).cloned()
    }
}
