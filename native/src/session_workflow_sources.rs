//! Composited-base-image selection for saved sessions; borrow image references without reading files or copying parsed image strings.
use super::{check, Error};
use crate::{
    graph_image::{Graph, Kind, Node, Output, Port},
    loom_capability::Capability,
};
use serde_json::{Map, Value};
use std::sync::atomic::AtomicBool;

#[derive(Default)]
struct Propagation {
    accept_upstream: Option<bool>,
    locally_edited: Option<bool>,
}
otter_core::impl_json_object! {
    for Propagation (allow_unknown) {
        def "acceptUpstream" => accept_upstream: Option<bool>,
        def "locallyEdited" => locally_edited: Option<bool>,
    }
}
/// References remain valid until consumer callbacks finish; borrowed paths grant no cross-stage read authority.
pub fn with_sources<T>(
    saved: &[u8],
    catalog: &[Value],
    cancel: &AtomicBool,
    consume: impl FnOnce(&crate::session_document::Document<'_>, &[Option<&str>]) -> Result<T, Error>,
) -> Result<T, Error> {
    check(cancel)?;
    let document = crate::session_document::decode(saved).map_err(|_| Error::Session)?;
    with_document_sources(&document, catalog, cancel, |sources| {
        consume(&document, sources)
    })
}

pub(crate) fn with_document_sources<T>(
    document: &crate::session_document::Document<'_>,
    catalog: &[Value],
    cancel: &AtomicBool,
    consume: impl FnOnce(&[Option<&str>]) -> Result<T, Error>,
) -> Result<T, Error> {
    check(cancel)?;
    // Session decoding already retains each window's original propagation fields; do not rescan the entire JSON with inline images.
    let mut flags = Vec::with_capacity(document.windows.len());
    for window in &document.windows {
        check(cancel)?;
        flags.push(
            window
                .sticker_edit_propagation
                .map(|raw| serde_json::from_str::<Propagation>(raw.get()))
                .transpose()
                .map_err(|_| Error::Content)?,
        );
    }
    // Parameters/committed outputs may carry inline images; retain a bounded byte budget for this extra JSON view.
    let bytes = document
        .windows
        .iter()
        .try_fold(0usize, |sum, window| {
            sum.checked_add(window.params.map_or(0, |v| v.get().len()))?
                .checked_add(window.outputs.map_or(0, |v| v.get().len()))
        })
        .ok_or(Error::Budget)?;
    let _lease = crate::pixels::reserve(bytes).ok_or(Error::Budget)?;
    let mut parameters = Vec::new();
    let mut outputs = Vec::new();
    let mut inputs = Vec::new();
    let mut capability_outputs = Vec::new();
    let capabilities: Vec<_> = document
        .windows
        .iter()
        .map(|window| {
            window
                .art_id
                .as_deref()
                .and_then(|id| catalog.iter().find(|v| v["id"].as_str() == Some(id)))
                .and_then(Capability::new)
        })
        .collect();
    for (index, window) in document.windows.iter().enumerate() {
        check(cancel)?;
        parameters.push(super::content::parameters(window, catalog)?);
        let values: Map<String, Value> = match window.outputs {
            Some(raw) if raw.get() != "null" => {
                serde_json::from_str(raw.get()).map_err(|_| Error::Content)?
            }
            _ => Map::new(),
        };
        if values.len() > crate::graph_image::MAX_PORTS {
            return Err(Error::Budget);
        }
        outputs.push(values);
        let capability = capabilities[index].as_ref();
        let ports = if window.is_art() {
            capability
                .as_ref()
                .filter(|c| c.has_input_definitions())
                .map(|c| {
                    // Graph resolution uses complete capability inputs, not panel-visible port filtering.
                    c.inputs()
                        .take(crate::graph_image::MAX_PORTS + 1)
                        .map(|p| Port {
                            name: p.name,
                            kind: p.kind,
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_else(|| {
                    vec![Port {
                        name: "input_image",
                        kind: "image",
                    }]
                })
        } else {
            vec![Port {
                name: "image",
                kind: "image",
            }]
        };
        inputs.push(ports);
        capability_outputs.push(
            capability
                .as_ref()
                .map(|c| {
                    c.outputs()
                        .take(crate::graph_image::MAX_PORTS + 1)
                        .map(|p| Port {
                            name: p.name,
                            kind: p.kind,
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
        );
    }
    let values: Vec<Vec<_>> = outputs
        .iter()
        .map(|v| {
            v.iter()
                .map(|(k, v)| (k.as_str(), Output::from_json(v)))
                .collect()
        })
        .collect();
    let nodes: Vec<_> = document
        .windows
        .iter()
        .enumerate()
        .map(|(index, window)| {
            let flags = flags[index].as_ref();
            Node {
                id: &document.workspace.units()[index],
                kind: if window.is_art() {
                    Kind::Art
                } else {
                    Kind::Sticker
                },
                inputs: &inputs[index],
                outputs: &[],
                capability_inputs: window.is_art().then_some(inputs[index].as_slice()),
                capability_outputs: &capability_outputs[index],
                values: &values[index],
                source: window.src.as_deref(),
                preview: window.preview_src.as_deref(),
                manual_image: parameters[index].get("image_path").and_then(Value::as_str),
                input_disabled: parameters[index].get("image").and_then(Value::as_str)
                    == Some(crate::graph_params::DISABLED),
                accept_upstream: flags.and_then(|p| p.accept_upstream) != Some(false),
                locally_edited: flags.and_then(|p| p.locally_edited) == Some(true),
                pending: false,
            }
        })
        .collect();
    let graph = Graph::new(&nodes, document.workspace.links()).map_err(|_| Error::Content)?;
    let sources = document
        .windows
        .iter()
        .enumerate()
        .map(|(index, window)| {
            let display = graph.image(nodes[index].id);
            let own = window.src.as_deref().filter(|v| !v.is_empty());
            let preview = window.preview_src.as_deref().filter(|v| !v.is_empty());
            if window
                .rasterized_annotation_layer_src
                .as_deref()
                .is_some_and(|v| !v.is_empty())
            {
                own.or(display).or(preview)
            } else {
                display.or(preview).or(own)
            }
        })
        .collect::<Vec<_>>();
    check(cancel)?;
    consume(&sources)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_workflow_sources_tests.rs"]
mod tests;
