//! Single-row Node Inspector projection for PinSettings Tab 3 (`节点`):
//! - Top `3 × 2` pure-icon grid (`[Relay, Endpoints, Notify]` + `[Upstream, Parameter, Run]`)
//! - Scrollable 1-option-per-row list unifying input ports, all non-secret capability/sticker parameters, and output ports,
//!   each prefixed by a front eye toggle controlling external endpoint-rail visibility (`portVisibility`).
use super::{
    capability_parameter_menu::Snapshot as ParamSnapshot, configuration_stamp::Stamp,
    document_window::parameter_panel, execution_start, node_settings,
    parameter_action::Action as ParamAction, parameter_slider::Range, parameter_value::Spec, State,
};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum TopSlot {
    Relay = 0,
    Endpoints = 1,
    Notify = 2,
    Upstream = 3,
    Parameter = 4,
    Run = 5,
}

impl TopSlot {
    pub(in crate::desktop) const ALL: [Self; 6] = [
        Self::Relay,
        Self::Endpoints,
        Self::Notify,
        Self::Upstream,
        Self::Parameter,
        Self::Run,
    ];

    pub(in crate::desktop) fn node_action(self) -> Option<node_settings::Action> {
        Some(match self {
            Self::Relay => node_settings::Action::Relay,
            Self::Endpoints => node_settings::Action::Endpoints,
            Self::Notify => node_settings::Action::Notify,
            Self::Upstream => node_settings::Action::Upstream,
            Self::Parameter => node_settings::Action::Parameter,
            Self::Run => return None,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desktop) struct TopCell {
    pub slot: TopSlot,
    pub active: bool,
    pub enabled: bool,
    pub tip: String,
}

#[derive(Clone, PartialEq)]
pub(in crate::desktop) enum RowControl {
    Port {
        output: bool,
    },
    StickerImage {
        text: String,
        enabled: bool,
        has_asset: bool,
        disabled: bool,
    },
    Boolean {
        choice_idx: usize,
        checked: bool,
        enabled: bool,
    },
    Select {
        options: Vec<(usize, String, bool)>,
        current: String,
        enabled: bool,
    },
    Number {
        choice_idx: usize,
        spec: Spec,
        text: String,
        range: Option<Range>,
        linked: bool,
        enabled: bool,
    },
    Text {
        choice_idx: usize,
        spec: Spec,
        text: String,
        linked: bool,
        enabled: bool,
    },
    Trigger {
        choice_idx: usize,
        text: String,
        swatch: Option<u32>,
        clear_idx: Option<usize>,
        enabled: bool,
    },
}

#[derive(Clone, PartialEq)]
pub(in crate::desktop) struct NodeRow {
    pub id: String,
    pub label: String,
    pub tip: String,
    pub port_name: Option<String>,
    pub eye_visible: bool,
    pub eye_enabled: bool,
    pub reset_idx: Option<usize>,
    pub disable_idx: Option<(usize, bool)>,
    pub control: RowControl,
}

#[derive(Clone)]
pub(in crate::desktop) struct NodeSnapshot {
    pub stamp: Stamp,
    pub params: Option<Rc<ParamSnapshot>>,
    pub top: [TopCell; 6],
    pub rows: Vec<NodeRow>,
}

fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(128)
        .collect()
}

pub(in crate::desktop) fn capture(state: &State) -> NodeSnapshot {
    let stamp = Stamp::capture(state);
    let art = state.is_art();
    let has_execution = state.selected_art.borrow().is_some();
    let base_enabled = parameter_panel::available(state);
    let settings = state.node_settings.get();

    let mut checked = [false; 5];
    for f in node_settings::fields(state) {
        checked[match f.action {
            node_settings::Action::Endpoints => 0,
            node_settings::Action::Upstream => 1,
            node_settings::Action::Parameter => 2,
            node_settings::Action::Notify => 3,
            node_settings::Action::Relay => 4,
        }] = f.checked;
    }

    let tr = crate::ui_text::text;
    let top = [
        TopCell {
            slot: TopSlot::Relay,
            active: !art && checked[4],
            enabled: base_enabled && !art,
            tip: tr("node-accept-upstream-edits").into(),
        },
        TopCell {
            slot: TopSlot::Endpoints,
            active: !settings.hide_collapsed_endpoints,
            enabled: base_enabled,
            tip: tr(if settings.hide_collapsed_endpoints {
                "node-hidden-endpoints-hint"
            } else {
                "node-shown-endpoints-hint"
            })
            .into(),
        },
        TopCell {
            slot: TopSlot::Notify,
            active: checked[3],
            enabled: base_enabled && (!art || has_execution),
            tip: tr("node-notify-downstream-hint").into(),
        },
        TopCell {
            slot: TopSlot::Upstream,
            active: art && checked[1],
            enabled: base_enabled && art && has_execution,
            tip: tr("node-run-on-upstream").into(),
        },
        TopCell {
            slot: TopSlot::Parameter,
            active: art && checked[2],
            enabled: base_enabled && art && has_execution,
            tip: tr("node-run-on-parameter").into(),
        },
        TopCell {
            slot: TopSlot::Run,
            active: false,
            enabled: base_enabled && art && execution_start::available(state),
            tip: tr("node-run-once").into(),
        },
    ];

    let catalog = state.link_catalog.borrow().clone();
    let endpoint = catalog
        .as_ref()
        .and_then(|c| c.endpoints.iter().find(|e| e.unit == state.unit_id));
    let port_state = |name: &str, output: bool| -> (Option<String>, bool, bool) {
        if let Some(ep) = endpoint {
            let (names, vis) = if output {
                (&ep.outputs, &ep.output_visibility)
            } else {
                (&ep.inputs, &ep.input_visibility)
            };
            if let Some(idx) = names.iter().position(|n| n == name) {
                return (
                    Some(name.into()),
                    vis.get(idx).copied().unwrap_or(true),
                    base_enabled,
                );
            }
            (None, false, false)
        } else {
            (Some(name.into()), true, false)
        }
    };

    let mut rows = Vec::new();
    let params = ParamSnapshot::capture(state).map(Rc::new);

    if !art {
        let cfg = state.sticker_input.snapshot();
        let text = if cfg.disabled {
            tr("parameter-disable-image").into()
        } else if let Some(asset) = &cfg.asset {
            clean(&asset.filename)
        } else {
            tr("pin-node-upload-image").into()
        };
        let (port_name, eye_visible, eye_enabled) = port_state("image", false);
        rows.push(NodeRow {
            id: "image".into(),
            label: "image".into(),
            tip: format!("image · {text}"),
            port_name,
            eye_visible,
            eye_enabled,
            reset_idx: None,
            disable_idx: None,
            control: RowControl::StickerImage {
                text,
                enabled: base_enabled,
                has_asset: cfg.asset.is_some(),
                disabled: cfg.disabled,
            },
        });
    } else if let Some(ep) = endpoint {
        for name in ep.inputs.iter().take(ep.parameter_start) {
            let (port_name, eye_visible, eye_enabled) = port_state(name, false);
            rows.push(NodeRow {
                id: name.clone(),
                label: clean(name),
                tip: format!("{} · {}", clean(name), tr("pin-node-port-in")),
                port_name,
                eye_visible,
                eye_enabled,
                reset_idx: None,
                disable_idx: None,
                control: RowControl::Port { output: false },
            });
        }
    }

    let selected = state.selected_art.borrow();
    let capability = selected.as_ref().and_then(|sel| {
        sel.catalog
            .handshake
            .arts()
            .iter()
            .filter_map(crate::loom_capability::Capability::new)
            .find(|c| c.id == sel.parameters.art_id())
    });

    if let (Some(cap), Some(snap)) = (&capability, &params) {
        for p in cap.parameters().filter(|p| !p.secret) {
            // Avoid duplicating a stream input already listed above.
            if rows.iter().any(|r| r.id == p.id) {
                rows.retain(|r| r.id != p.id);
            }
            let linked = state
                .parameter_view
                .borrow()
                .as_ref()
                .is_some_and(|v| v.current(state) && v.linked.iter().any(|id| id == p.id));
            let mut primary = Vec::new();
            let mut reset_idx = None;
            let mut disable_idx = None;
            for (idx, choice) in snap
                .choices
                .iter()
                .enumerate()
                .filter(|(_, c)| c.id == p.id)
            {
                match choice.action {
                    ParamAction::Reset(_) => reset_idx = Some(idx),
                    ParamAction::ToggleDisabled(_) => disable_idx = Some((idx, choice.checked)),
                    _ => primary.push(idx),
                }
            }
            if primary.is_empty() && disable_idx.is_none() {
                continue;
            }
            let label = clean(p.label);
            let (port_name, eye_visible, eye_enabled) = port_state(p.id, false);
            let control = build_param_control(&p, snap, &primary, linked, base_enabled);
            let Some(control) = control else {
                continue;
            };
            let tip = build_tip(&label, &control);
            rows.push(NodeRow {
                id: p.id.into(),
                label,
                tip,
                port_name,
                eye_visible,
                eye_enabled,
                reset_idx,
                disable_idx,
                control,
            });
        }
    }

    if let Some(ep) = endpoint {
        for name in &ep.outputs {
            let (port_name, eye_visible, eye_enabled) = port_state(name, true);
            rows.push(NodeRow {
                id: format!("out:{name}"),
                label: clean(name),
                tip: format!("{} · {}", clean(name), tr("pin-node-port-out")),
                port_name,
                eye_visible,
                eye_enabled,
                reset_idx: None,
                disable_idx: None,
                control: RowControl::Port { output: true },
            });
        }
    } else {
        rows.push(NodeRow {
            id: "out:output".into(),
            label: "output".into(),
            tip: format!("output · {}", tr("pin-node-port-out")),
            port_name: Some("output".into()),
            eye_visible: true,
            eye_enabled: false,
            reset_idx: None,
            disable_idx: None,
            control: RowControl::Port { output: true },
        });
    }

    NodeSnapshot {
        stamp,
        params,
        top,
        rows,
    }
}

fn build_param_control(
    p: &crate::loom_capability::Parameter<'_>,
    snap: &ParamSnapshot,
    primary: &[usize],
    linked: bool,
    base_enabled: bool,
) -> Option<RowControl> {
    let first = *primary.first()?;
    let c0 = &snap.choices[first];
    let enabled = base_enabled && c0.enabled;
    match p.widget.as_str() {
        "checkbox" | "switch" => Some(RowControl::Boolean {
            choice_idx: first,
            checked: c0.checked,
            enabled,
        }),
        "select" | "radio" => {
            let options: Vec<(usize, String, bool)> = primary
                .iter()
                .map(|&i| {
                    let ch = &snap.choices[i];
                    let txt = clean(ch.label.split_once('：').map_or(&ch.label, |(_, r)| r));
                    (i, txt, ch.checked)
                })
                .collect();
            let current = options
                .iter()
                .find(|(_, _, sel)| *sel)
                .map(|(_, t, _)| t.clone())
                .unwrap_or_default();
            Some(RowControl::Select {
                options,
                current,
                enabled,
            })
        }
        _ => match &c0.action {
            ParamAction::Edit(spec, text) if spec.number => Some(RowControl::Number {
                choice_idx: first,
                range: spec.slider(text),
                spec: spec.clone(),
                text: text.clone(),
                linked,
                enabled,
            }),
            ParamAction::Edit(spec, text) => Some(RowControl::Text {
                choice_idx: first,
                spec: spec.clone(),
                text: text.clone(),
                linked,
                enabled,
            }),
            ParamAction::Color(val) => Some(RowControl::Trigger {
                choice_idx: first,
                text: if val.trim().is_empty() {
                    crate::ui_text::text("pin-node-choose-color").into()
                } else {
                    clean(val)
                },
                swatch: super::color_dialog::parse_hex(val)
                    .map(|c| u32::from_be_bytes([0, c.0, c.1, c.2])),
                clear_idx: primary.get(1).copied(),
                enabled,
            }),
            ParamAction::File => Some(RowControl::Trigger {
                choice_idx: first,
                text: crate::ui_text::text("parameter-choose-file").into(),
                swatch: None,
                clear_idx: None,
                enabled,
            }),
            _ => None,
        },
    }
}

fn build_tip(label: &str, control: &RowControl) -> String {
    match control {
        RowControl::Boolean { checked, .. } => format!(
            "{label}: {}",
            crate::ui_text::text(if *checked {
                "pin-node-bool-on"
            } else {
                "pin-node-bool-off"
            })
        ),
        RowControl::Select { current, .. } => format!("{label}: {current}"),
        RowControl::Number { text, .. } | RowControl::Text { text, .. } => {
            format!("{label}: {text}")
        }
        RowControl::Trigger { text, .. } | RowControl::StickerImage { text, .. } => {
            format!("{label}: {text}")
        }
        RowControl::Port { output } => format!(
            "{label} ({})",
            crate::ui_text::text(if *output {
                "pin-node-port-out"
            } else {
                "pin-node-port-in"
            })
        ),
    }
}
