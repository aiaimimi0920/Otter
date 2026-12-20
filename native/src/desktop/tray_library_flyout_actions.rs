//! Selection order is the transfer order. Frozen writes use the application's
//! single writer; history export reuses original-file validation and leases.
use super::*;
use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;
impl Panel {
    pub(super) unsafe fn action(&mut self, m: &mut Model, h: Hit) -> Result<()> {
        match h {
            Hit::Header => {
                self.intent = match m.lib {
                    0 => Some(Intent::Open),
                    1 => Some(Intent::Settings),
                    _ => None,
                }
            }
            Hit::Chip(i) => {
                let c = &m.data.colors[i];
                self.intent = Some(Intent::History(Action::Color(
                    crate::stroke_style::Color(c.rgb.r, c.rgb.g, c.rgb.b),
                    c.hex.to_ascii_uppercase(),
                )))
            }
            Hit::Recap(i) => {
                self.intent = m.data.screenshots[i]
                    .last_region()
                    .map(|r| Intent::History(Action::Recapture(r)))
            }
            Hit::Delete(i) if m.lib == 0 => {
                let shot = &m.data.screenshots[i];
                let mut view = self.history.borrow_mut();
                if view.data.by_key(&shot.key).is_some() {
                    view.remove_screenshot(&shot.id);
                    m.data = view.data.clone();
                    m.filter();
                    self.history_previews.retain_current(&m.data);
                    m.thumbs = m
                        .data
                        .screenshots
                        .iter()
                        .enumerate()
                        .filter_map(|(i, s)| Some((i, self.history_previews.get(s)?.small.clone())))
                        .collect()
                }
            }
            Hit::Card(_) | Hit::Delete(_) | Hit::Paste | Hit::Batch => {
                let ids = match h {
                    Hit::Card(i) | Hit::Delete(i) => vec![i],
                    _ => m.selected.clone(),
                };
                if ids.is_empty() {
                    return Ok(());
                }
                if m.lib == 0 {
                    let Some(items) = ids
                        .iter()
                        .map(|&i| {
                            let s = &m.data.screenshots[i];
                            Some((s.key.clone(), self.history_previews.get(s)?.image.clone()))
                        })
                        .collect::<Option<Vec<_>>>()
                    else {
                        // A click on a still-decoding card must not disappear.
                        if self.loading.job.is_some()
                            || self.history_previews.batch(&m.data).is_some()
                        {
                            self.loading.deferred = Some(h);
                            return Ok(());
                        }
                        return Err(E_FAIL.into());
                    };
                    if h == Hit::Batch {
                        let root =
                            desktop::drag_input::profile().map_err(|_| Error::from(E_FAIL))?;
                        let profile = self.history.borrow().profile_root.clone();
                        let inputs = items
                            .into_iter()
                            .zip(ids)
                            .enumerate()
                            .map(|(n, ((_, image), i))| {
                                let s = &m.data.screenshots[i];
                                desktop::drag_prepare::Input::from_history_original(
                                    image,
                                    profile.clone(),
                                    s.original_digest.clone(),
                                    s.pending_original.clone(),
                                    root.clone(),
                                    format!("history_{}_{}x{}", n + 1, s.width, s.height),
                                    Default::default(),
                                )
                            })
                            .collect();
                        let sequence = GetClipboardSequenceNumber();
                        if sequence != 0 {
                            self.copy = Some((
                                sequence,
                                desktop::drag_batch_prepare::Job::start(inputs)
                                    .map_err(|_| Error::from(E_FAIL))?,
                            ))
                        }
                    } else {
                        self.intent = Some(Intent::History(Action::ReuseBatch(items)))
                    }
                } else if let Some(s) = &self.source {
                    let remove = matches!(h, Hit::Batch | Hit::Delete(_));
                    let rows = ids.into_iter().map(|i| Choice {
                        remove,
                        source: s.clone(),
                        kind: kind(m.lib),
                        entry_id: m.entries[i].id.clone(),
                    });
                    if remove {
                        self.deletes.extend(rows)
                    } else {
                        self.intent = Some(Intent::Restore(rows.collect()))
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) unsafe fn poll_copy(&mut self, hwnd: HWND) -> Result<bool> {
        let Some((seq, job)) = &mut self.copy else {
            return Ok(false);
        };
        let Some(output) = job.take_ready() else {
            return Ok(false);
        };
        let seq = *seq;
        self.copy = None;
        let Some(ready) = output.map_err(|_| Error::from(E_FAIL))? else {
            return Ok(false);
        };
        if GetClipboardSequenceNumber() != seq {
            return Ok(false);
        }
        let (paths, _preview, _lease, _handles) = ready
            .commit_with_handles(&Default::default())
            .map_err(|_| Error::from(E_FAIL))?;
        desktop::clipboard::copy_files_checked(hwnd, &paths, seq, || {
            IsWindow(Some(hwnd)).as_bool()
        })?;
        Ok(true)
    }
    pub(in crate::desktop) fn retire(&mut self) -> Option<desktop::drag_batch_prepare::Job> {
        self.window = None;
        let (_, job) = self.copy.take()?;
        job.cancel();
        Some(job)
    }
    pub(in crate::desktop) unsafe fn deliver(
        self,
        hwnd: HWND,
        state: &State,
        point: POINT,
    ) -> Result<bool> {
        let Some(intent) = self.intent else {
            return Ok(false);
        };
        if !state.lifetime.owns(hwnd) || state.modals.blocked() {
            return Ok(true);
        }
        match intent {
            Intent::Open => history::open_or_focus(state),
            Intent::Settings => desktop::reference_ui::preferences_at(
                hwnd,
                state,
                desktop::preferences_dialog::Page::Recycle,
                Some(point),
            )?,
            Intent::History(action) => {
                let mut v = self.history.borrow_mut();
                if v.action.is_none() {
                    v.action = Some((history::origin(state), action))
                }
            }
            Intent::Restore(rows) => {
                let mut it = rows.into_iter();
                let Some(first) = it.next() else {
                    return Ok(true);
                };
                if state.frozen_library.borrow().request.is_some() {
                    return Ok(true);
                }
                frozen_library_ui::enqueue(hwnd, state, first, point)?;
                let mut v = state.frozen_library.borrow_mut();
                if v.request.is_some() {
                    v.batch.extend(it.map(|choice| frozen_library_ui::Request {
                        choice,
                        origin: state.unit_id.clone(),
                        target: popup_menu::target::MenuTarget::capture(&state.canvas.borrow()),
                        point,
                    }))
                }
            }
        }
        Ok(true)
    }
}
