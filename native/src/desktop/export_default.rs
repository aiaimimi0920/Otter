//! Default PNG saving isolates directories from the baseline; freeze snapshots only on explicit commands, with directory creation/encoding/allocation in workers.
use super::{export, State};
use std::path::{Path, PathBuf};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsWindow};

pub(in crate::desktop) unsafe fn start(hwnd: HWND, state: &State) {
    if state.modals.blocked() || state.export.borrow().is_some() || !IsWindow(Some(hwnd)).as_bool()
    {
        return;
    }
    let override_root = std::env::var_os("OTTER_NATIVE_PROFILE_DIR");
    let local = std::env::var_os("LOCALAPPDATA");
    // --settings selects configuration only; arbitrary imported-file parent directories are not authorized as default image-output destinations.
    let root =
        crate::settings_profile::select(None, override_root.as_deref(), local.as_deref(), false)
            .and_then(|selection| {
                selection
                    .and_then(|value| value.path.parent().map(Path::to_path_buf))
                    .ok_or("Missing native profile")
            });
    let root = match root {
        Ok(root) => root,
        Err(error) => {
            super::report(hwnd, error);
            return;
        }
    };
    let prepared = match prepare(state, root) {
        Ok(Some(prepared)) => prepared,
        Ok(None) => return,
        Err(error) => {
            super::report(hwnd, &error);
            return;
        }
    };
    super::schedule(hwnd, state, || {
        super::ExportJob::start_with_outcome(move || {
            let (path, extent) = prepared.save()?;
            Ok(super::Outcome::Published(path, extent, false))
        })
    });
}

struct Prepared {
    root: PathBuf,
    stem: String,
    image: crate::desktop::image::Image,
    editor: crate::editor::Editor,
    opacity: f32,
    style: export::style::Snapshot,
    wrapper: Option<export::source_resolution::beautify::Settings>,
    app: Option<String>,
}
fn prepare(state: &State, root: PathBuf) -> Result<Option<Prepared>, String> {
    if state.modals.blocked() || state.export.borrow().is_some() {
        return Ok(None);
    }
    if !crate::desktop::display_snapshot::ready(state) {
        return Err(crate::ui_text::text("display-output-edit-pending").into());
    }
    let snapshot = crate::desktop::display_snapshot::output(
        &state.canvas.borrow(),
        state.resolved_display.borrow().as_ref(),
    );
    let Some((image, editor)) = snapshot else {
        return Ok(None);
    };
    let name =
        crate::desktop::export_naming::suggested(state).ok_or("Cannot render PNG filename")?;
    let stem = name
        .strip_suffix(".png")
        .ok_or("Invalid PNG filename")?
        .to_owned();
    let opacity = state.canvas.borrow().normal_opacity;
    Ok(Some(Prepared {
        root,
        stem,
        image,
        editor,
        opacity,
        wrapper: state
            .appearance
            .saved_template()
            .filter(|(template, _)| template.enabled)
            .map(|(template, balance)| {
                export::source_resolution::beautify::Settings::from_template(&template, balance)
            }),
        app: super::source_app(state),
        style: export::style::Snapshot::capture_output(
            &state.canvas.borrow(),
            state.resolved_display.borrow().as_ref(),
        ),
    }))
}
impl Prepared {
    fn save(self) -> Result<(PathBuf, (u32, u32)), String> {
        if !self.root.is_absolute() {
            return Err("Default save directory must be absolute".into());
        }
        let directory = self.root.join("saved");
        // Reject existing final reparse-point directories; this is not a complete sandbox against malicious ancestor-path races.
        for path in [&self.root, &directory] {
            crate::profile_directory::validate(path).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
        for path in [&self.root, &directory] {
            crate::profile_directory::validate(path).map_err(|e| e.to_string())?;
        }
        let mark = super::ExportPreference::load(Some(&self.root))?.mark;
        // Keep the streaming PNG path for undecorated (especially long) pins.
        if self.wrapper.is_none() && !mark.has_any() {
            return self.style.save_incremented(
                &directory,
                &self.stem,
                &self.image,
                &self.editor,
                self.opacity,
                &mark,
            );
        }
        // Match the panel's composition order, including the source app and invisible mark.
        let draft = export::preview_surface::Draft {
            source: std::sync::Arc::new(export::codec::Source {
                image: self.image,
                editor: self.editor,
                opacity: self.opacity,
                style: self.style,
            }),
            format: export::codec::Format::Png,
            wrapper: self.wrapper,
            mark: mark.has_any().then_some((mark, self.app)),
            clock: Default::default(),
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut extent = (0, 0);
        let bytes = draft
            .encode_measured(&stop, &mut extent)
            .map_err(|e| e.to_string())?;
        use std::io::Write;
        let (mut file, path) = crate::file_naming::allocate::create_unique_file(
            &directory,
            &self.stem,
            Some("png"),
            &stop,
        )
        .map_err(|e| format!("Cannot create export: {e}"))?;
        file.write_all(&bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| {
                format!(
                    "Export write incomplete; new output retained at {}: {e}",
                    path.display()
                )
            })?;
        Ok((path, extent))
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-capture")))]
#[path = "export_default_tests.rs"]
mod tests;
