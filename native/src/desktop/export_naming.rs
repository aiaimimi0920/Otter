//! Baseline default PNG names: local date, hundredths of a second, and actual export dimensions; read the clock only on explicit export.
use super::{display_snapshot, State};
use otter_media::file_naming::export::{render_stem, Pattern};
use windows::Win32::System::SystemInformation::GetLocalTime;

pub(super) fn suggested(state: &State) -> Option<String> {
    suggested_for(state, Pattern::Save)
}
pub(super) fn render_capture_stem(state: &State, dimensions: (u32, u32)) -> Option<String> {
    card_stem(state, dimensions, &state.unit_id, None)
}
pub(super) fn save_stem(state: &State) -> Option<String> {
    suggested_stem(state, Pattern::Save)
}
pub(super) fn card_stem(
    state: &State,
    dimensions: (u32, u32),
    unit: &crate::workspace_id::UnitId,
    meta: Option<&super::capture_window_meta::Meta>,
) -> Option<String> {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or(0)
        .to_string();
    let context = crate::file_naming::Context {
        app: "Otter",
        kind: "image",
        label: "image",
        unit_id: unit.as_str(),
        source_app: meta.map_or("", |m| m.app.as_str()),
        window_title: meta.map_or("", |m| m.title.as_str()),
        width: Some(dimensions.0),
        height: Some(dimensions.1),
        ..Default::default()
    };
    render_stem(
        unsafe { GetLocalTime() },
        &state.naming.borrow(),
        &context,
        &timestamp,
        Pattern::Save,
    )
}
#[allow(dead_code)]
pub(super) fn suggested_as(state: &State, ext: &str) -> Option<String> {
    suggested_stem(state, Pattern::Save).map(|stem| format!("{stem}.{ext}"))
}
pub(super) fn suggested_clipboard(state: &State) -> Option<String> {
    suggested_for(state, Pattern::Clipboard)
}
pub(super) fn suggested_drag(state: &State) -> Option<String> {
    suggested_for(state, Pattern::Drag)
}
fn suggested_for(state: &State, pattern: Pattern) -> Option<String> {
    suggested_stem(state, pattern).map(|s| format!("{s}.png"))
}
fn suggested_stem(state: &State, pattern: Pattern) -> Option<String> {
    if let Some(stem) = &state.frame_name {
        return Some(stem.clone());
    }
    let dimensions = display_snapshot::dimensions(
        &state.canvas.borrow(),
        state.resolved_display.borrow().as_ref(),
    )?;
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or(0)
        .to_string();
    super::naming_context::with_context(state, dimensions, |context| {
        render_stem(
            unsafe { GetLocalTime() },
            &state.naming.borrow(),
            context,
            &timestamp,
            pattern,
        )
    })?
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suggested_dimensions_follow_committed_crop_not_viewport() {
        let image = super::super::image::Image {
            width: 4,
            height: 4,
            pixels: vec![255; 64].into(),
        };
        let state = State::new(Some(image.clone()), false).unwrap();
        let mut editor = crate::editor::Editor::with_layers(crate::erase_layers::Layers {
            size: (4, 4),
            base: image.pixels.clone(),
            annotation_size: None,
            annotations: None,
        })
        .unwrap();
        editor
            .crop_to(crate::crop_geometry::Rect {
                x: 1.0,
                y: 1.0,
                width: 2.0,
                height: 2.0,
            })
            .unwrap();
        {
            let mut canvas = state.canvas.borrow_mut();
            canvas.editor = editor;
            canvas.viewport.scale = 3.0;
            canvas.viewport.origin = crate::viewport::Point { x: -100.0, y: 50.0 };
        }
        assert!(suggested(&state).unwrap().ends_with("_2x2.png"));
        assert_eq!(
            super::super::export::dimensions(&image, Some(&state.canvas.borrow().editor)).unwrap(),
            (2, 2)
        );
    }
}
