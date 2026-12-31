//! Prepare all batch windows before adding them to the application together; capacity/window-creation failures release staged owners without showing a partial batch.
use super::*;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "application_external_text_paste_tests.rs"]
mod external_text;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-canvas")))]
#[path = "application_pin_palette_tests.rs"]
mod palette_tests;
#[path = "application_paste_target.rs"]
mod paste_target;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "otter_cli_pin_tests.rs"]
mod otter_cli_pin;

impl Application {
    pub(in crate::desktop) unsafe fn add_prepared(
        &mut self,
        pins: Vec<super::super::open_image::PreparedDocument>,
        visible: bool,
    ) -> Result<()> {
        self.add_grouped(pins, visible, None)
    }
    pub(in crate::desktop) unsafe fn add_grouped(
        &mut self,
        pins: Vec<super::super::open_image::PreparedDocument>,
        visible: bool,
        group: Option<String>,
    ) -> Result<()> {
        // A free-drag capture needs its panel HWND and priority watcher, not
        // dozens of hidden controls. Ctrl+E/F4 prepares them before showing.
        let defer_strip = matches!(pins.as_slice(), [pin] if pin.ordinary_capture && pin.record_history && !pin.edit_on_open);
        self.stage_import(pins, visible, group, |app, state, observe, frame| {
            if let Some(frame) = frame {
                app.prepare_window_at(state, observe, frame)
            } else {
                app.prepare_import_window(state, observe, !defer_strip)
            }
        })
    }
    #[cfg(any(test, debug_assertions, feature = "smoke-test"))]
    pub(super) unsafe fn add_prepared_with(
        &mut self,
        pins: Vec<super::super::open_image::PreparedDocument>,
        visible: bool,
        prepare: impl FnMut(
            &Self,
            State,
            bool,
            Option<crate::pin_geometry::PinRect>,
        ) -> Result<DocumentWindow>,
    ) -> Result<()> {
        self.stage_import(pins, visible, None, prepare)
    }
    unsafe fn stage_import(
        &mut self,
        mut pins: Vec<super::super::open_image::PreparedDocument>,
        visible: bool,
        group: Option<String>,
        mut prepare: impl FnMut(
            &Self,
            State,
            bool,
            Option<crate::pin_geometry::PinRect>,
        ) -> Result<DocumentWindow>,
    ) -> Result<()> {
        if pins.is_empty()
            || pins.len() > super::super::open_job::MAX_BATCH
            || self.documents.len().saturating_add(pins.len()) > crate::workspace::MAX_UNITS
        {
            return Err(Error::new(
                E_OUTOFMEMORY,
                "Native import window budget exhausted",
            ));
        }
        let palette = if pins.len() == 1 {
            pins[0].palette_origin.take()
        } else if pins.iter().any(|pin| pin.palette_origin.is_some()) {
            return Err(Error::new(
                E_INVALIDARG,
                "Palette card must be opened alone",
            ));
        } else {
            None
        };
        let current = |app: &Self| {
            palette.as_ref().is_none_or(|origin| {
                app.workspace.contains(&origin.unit)
                    && app.documents.iter().any(|document| {
                        document.state.unit_id == origin.unit
                            && document.is_alive()
                            && origin.current(&document.state)
                    })
            })
        };
        if !current(self) {
            return Ok(());
        }
        self.documents
            .try_reserve(pins.len())
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot reserve imported windows"))?;
        let mut staged = Vec::new();
        staged
            .try_reserve_exact(pins.len())
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot reserve staged windows"))?;
        let mut placements = Vec::new();
        placements
            .try_reserve_exact(pins.len())
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot reserve clipboard placements"))?;
        let presentation: Vec<_> = pins
            .iter()
            .map(|pin| {
                (
                    pin.record_history,
                    !pin.record_history && pin.paste_origin.is_none(),
                    pin.ordinary_capture,
                    pin.edit_on_open,
                    pin.translate_on_open,
                )
            })
            .collect();
        let mut regions = Vec::new();
        regions
            .try_reserve_exact(pins.len())
            .map_err(|_| Error::new(E_OUTOFMEMORY, "Cannot reserve capture regions"))?;
        for mut pin in pins {
            regions.push(pin.ordinary_region.take());
            let request = pin
                .placement
                .take()
                .map(|request| self.editable_clipboard.borrow().refresh(&request));
            let frame = request
                .as_ref()
                .map(|request| self.paste_frame(request))
                .transpose()?;
            let origin = pin.paste_origin;
            let document = prepare(self, State::from_prepared(pin)?, visible, frame)?;
            if let Some(cursor) = origin.filter(|_| frame.is_none()) {
                // Position only hidden staged windows; do not borrow capture_origin's 1:1 screenshot-size semantics.
                SetWindowPos(
                    document.window.0,
                    None,
                    cursor.x,
                    cursor.y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
            if visible && presentation[staged.len()].3 {
                // Prepare the edit strip while the pin is still hidden. A
                // failure must not publish the unit, history, or paste anchor.
                crate::desktop::tool_panel::prepare(document.panel.0, &document.state)?;
                crate::desktop::edit_mode::toolbar_mode(document.window.0, &document.state, true)?;
            }
            staged.push(document);
            placements.push(request.zip(frame));
        }
        // Staging HWNDs can reenter the UI. Recheck before any unit is registered or shown.
        if !current(self) {
            return Ok(());
        }
        let start = self.documents.len();
        self.workspace
            .add_units(staged.iter().map(|document| document.state.unit_id.clone()))
            .map_err(|error| {
                Error::new(
                    E_FAIL,
                    format!("Cannot register imported workspace units: {error:?}"),
                )
            })?;
        // Group membership is part of admission, before visibility or history publication.
        let grouped = group.is_some();
        if let Some(name) = group {
            let units: Vec<_> = staged.iter().map(|doc| doc.state.unit_id.clone()).collect();
            let matches: Vec<_> = self
                .workspace
                .groups()
                .iter()
                .filter(|g| g.name == name)
                .cloned()
                .collect();
            let result = match matches.as_slice() {
                [] => self.create_group_for(&units, name, false),
                [g] if !g.hidden && !g.locked => self.assign_targets_to_group(&units, &g.id),
                _ => Err(Error::new(
                    E_INVALIDARG,
                    "Ambiguous, hidden or locked pin group",
                )),
            };
            if let Err(e) = result {
                self.workspace.retain_units(|id| !units.contains(id));
                return Err(e);
            }
        }
        self.documents.extend(staged);
        if grouped {
            self.sync_groups();
        }
        for (document, ((captured, _, ordinary, _, _), region)) in self.documents[start..]
            .iter()
            .zip(presentation.iter().zip(regions))
        {
            if let Some(region) = region.as_ref() {
                document
                    .state
                    .capture_history
                    .borrow_mut()
                    .record_region(region.clone());
            }
            crate::desktop::spotlight_blur_input::ensure_hydrated(
                document.window.0,
                &document.state,
            );
            if *ordinary {
                crate::desktop::export_image_autosave::pinned(&document.state);
            }
            if *captured {
                crate::desktop::capture_history_ui::record_with_region(
                    &document.state,
                    region.as_ref(),
                );
            }
        }
        // Only committed units advance the anchor; cancelled/failed staging is invisible.
        for (document, placement) in self.documents[start..].iter().zip(placements) {
            if let Some((request, frame)) = placement {
                self.editable_clipboard.borrow_mut().placed(
                    &request,
                    document.state.unit_id.clone(),
                    frame,
                );
            }
        }
        self.sync_capture_windows();
        if visible {
            for (document, (captured, show_panel, ordinary, edit, translate)) in
                self.documents[start..].iter().zip(presentation)
            {
                let _ = ShowWindow(document.window.0, SW_SHOWNORMAL);
                // Screenshots without explicit edit intent retain free dragging.
                if show_panel || edit {
                    let _ = ShowWindow(document.panel.0, SW_SHOWNOACTIVATE);
                } else if ordinary && document.is_alive() {
                    // Consume only a pending invalidation. Do not wait for an
                    // idle queue behind history, extension and pointer events.
                    let _ = windows::Win32::Graphics::Gdi::UpdateWindow(document.window.0);
                }
                // A promoted card is also ordinary, but must not feed back into the shelf.
                if ordinary && captured && document.is_alive() {
                    crate::desktop::quick_access_dock::mirror_pin(&document.state);
                }
                if translate && document.is_alive() {
                    crate::desktop::extension_overlay::translate_capture(
                        document.window.0,
                        &document.state,
                    );
                }
            }
        }
        Ok(())
    }
}
