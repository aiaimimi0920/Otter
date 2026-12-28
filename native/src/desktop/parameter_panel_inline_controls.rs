//! Real controls inside a 28-DIP capsule; typed options, numbers, and multiline dialogs retain the original Snapshot and commit transaction.
use super::*;
pub(super) unsafe fn build(ui: &Ui) -> Result<()> {
    let model = ui.model.borrow().clone();
    let mut b = Builder {
        ui,
        bindings: Vec::new(),
        placements: Vec::new(),
        captions: Vec::new(),
        y: 4,
        next: 1000,
    };
    for (rank, row) in model.rows.iter().enumerate() {
        b.y = rank as i32 * 36 + 4;
        if row.widget == "sticker-image" {
            if let Some(config) = &model.sticker {
                let hwnd = b.button(
                    "image:upload",
                    config
                        .asset
                        .as_ref()
                        .map_or(crate::ui_text::text("parameter-upload-image"), |a| {
                            a.filename.as_str()
                        }),
                    104,
                    96,
                    Kind::Sticker(model.stamp.clone(), desktop::sticker_input::Action::Upload),
                    !config.disabled,
                )?;
                if config.asset.is_none() {
                    b.captions
                        .push((hwnd, language::Caption::plain("parameter-upload-image")));
                }
            }
            continue;
        }
        let Some(snapshot) = &model.snapshot else {
            continue;
        };
        let Some(&index) = row.primary.first() else {
            continue;
        };
        let choice = &snapshot.choices[index];
        match &choice.action {
            Action::Edit(spec, initial) if !spec.multiline && row.widget != "textarea" => {
                let width = if spec.number { 40 } else { 96 };
                let edit = b.child(
                    w!("EDIT"),
                    initial,
                    WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                    if spec.number { 160 } else { 104 },
                    width,
                    20,
                )?;
                keyboard::install(edit)?;
                SendMessageW(
                    edit,
                    EM_SETLIMITTEXT,
                    Some(WPARAM(desktop::parameter_value::MAX_TEXT)),
                    None,
                );
                b.bindings.push(Binding {
                    hwnd: edit,
                    key: format!("{}:edit", row.id),
                    kind: Kind::Text {
                        snapshot: snapshot.clone(),
                        index,
                        spec: spec.clone(),
                        initial: initial.clone(),
                    },
                    enabled: choice.enabled,
                });
                if spec.number {
                    // Numbers and sliders both provide a track; the existing Spec alone interprets range and step.
                    if let Some(range) = spec.slider(initial) {
                        let rect = RECT {
                            left: 104,
                            top: b.y,
                            right: 156,
                            bottom: b.y + 20,
                        };
                        let slider = Rc::new(desktop::parameter_slider::Control::create_panel(
                            ui.hwnd.get(),
                            layout::scaled(rect, GetDpiForWindow(ui.hwnd.get())),
                            range,
                        )?);
                        b.placements.push((slider.handle(), rect));
                        b.bindings.push(Binding {
                            hwnd: slider.handle(),
                            key: format!("{}:slider", row.id),
                            kind: Kind::Slider(slider, edit, snapshot.clone(), index),
                            enabled: choice.enabled,
                        });
                    }
                }
            }
            Action::Set(_) if matches!(row.widget.as_str(), "select" | "radio") => {
                let combo = b.child(
                    w!("COMBOBOX"),
                    "",
                    WS_TABSTOP
                        | WS_VSCROLL
                        | WINDOW_STYLE(
                            CBS_DROPDOWNLIST as u32
                                | CBS_OWNERDRAWFIXED as u32
                                | CBS_HASSTRINGS as u32,
                        ),
                    104,
                    96,
                    180,
                )?;
                theme::options::resize(combo)?;
                let mut indices = Vec::new();
                for &index in &row.primary {
                    let option = &snapshot.choices[index];
                    if !matches!(option.action, Action::Set(_)) {
                        continue;
                    }
                    let label = model::option_label(&option.label);
                    if SendMessageW(
                        combo,
                        CB_ADDSTRING,
                        None,
                        Some(LPARAM(HSTRING::from(&label).as_ptr() as isize)),
                    )
                    .0 < 0
                    {
                        return Err(Error::from(E_OUTOFMEMORY));
                    }
                    if option.checked {
                        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(indices.len())), None);
                    }
                    indices.push(index);
                }
                b.bindings.push(Binding {
                    hwnd: combo,
                    key: format!("{}:options", row.id),
                    kind: Kind::Options(snapshot.clone(), indices),
                    enabled: choice.enabled,
                });
            }
            _ => {
                let label = match &choice.action {
                    Action::Edit(_, value) | Action::Color(value) => model::clean(value),
                    Action::Set(_) => {
                        if choice.checked {
                            "☑".into()
                        } else {
                            "☐".into()
                        }
                    }
                    Action::File => crate::ui_text::text("parameter-choose-file").into(),
                    _ => continue,
                };
                let hwnd = b.button(
                    &format!("{}:value", row.id),
                    &label,
                    104,
                    96,
                    Kind::Choice(snapshot.clone(), index),
                    choice.enabled,
                )?;
                if matches!(choice.action, Action::File) {
                    b.captions
                        .push((hwnd, language::Caption::plain("parameter-choose-file")));
                }
            }
        }
    }
    for (child, _) in &b.placements {
        inline_input::install(*child)?;
    }
    b.publish(HWND::default(), model.rows.len() as i32 * 36)
}
