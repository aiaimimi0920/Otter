//! Storage actions are one-shot commands, not part of the editable Preferences draft.
pub(in crate::desktop) use super::preferences_actions::{CacheCleanup, CacheReport};
use super::{
    preferences_layout::{format_bytes, Hit, Page, PrefsState},
    preferences_window::WindowHost,
    Session,
};
use crate::{
    session_library::{self, Kind},
    session_source::Source,
    ui_text::{format, text},
};
use std::path::PathBuf;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::InvalidateRect,
    UI::WindowsAndMessaging::{PostMessageW, WM_NULL},
};

#[derive(Clone, Copy)]
pub(in crate::desktop) enum Clear {
    Cache,
    Library(Kind),
    History,
}

pub(in crate::desktop) struct Request {
    pub action: Clear,
    pub root: Option<PathBuf>,
    pub source: Option<Source>,
    pub revision: Option<u64>,
}

pub(in crate::desktop) enum Feedback {
    Done,
    Cache(CacheReport),
    Changed,
    Failed,
    HistoryUnsaved,
}

#[derive(Default)]
pub(super) struct State {
    pending: Option<Clear>,
    busy: bool,
    // Use the identity behind the displayed counts, not just the number of items.
    source: Option<Source>,
    revision: Option<u64>,
}

pub(in crate::desktop) fn library_counts(source: Option<&Source>) -> (usize, usize) {
    let Some(source) = source else { return (0, 0) };
    let count = |kind| session_library::decode(source, kind).map_or(0, |lib| lib.entries().len());
    (count(Kind::RecycleBin), count(Kind::ReferenceLibrary))
}

impl PrefsState {
    pub(super) fn can_clear_storage(&self, hit: Hit) -> bool {
        if self.done || self.storage.busy || self.storage.pending.is_some() {
            return false;
        }
        let stats = &self.draft.storage_stats;
        match hit {
            Hit::CacheClear => stats.profile_dir.is_some() && stats.temp_files > 0,
            Hit::RecycleClear => stats.recycle_count > 0,
            Hit::FavClear => stats.favorite_count > 0,
            Hit::HistoryClear => stats.history_count > 0,
            _ => false,
        }
    }

    fn storage_feedback(&mut self, feedback: Feedback) {
        if let Feedback::Cache(CacheReport {
            remaining: Some(remaining),
            ..
        }) = &feedback
        {
            let stats = &mut self.draft.storage_stats;
            (stats.temp_bytes, stats.temp_files) = *remaining;
        }
        if !matches!(self.page, Page::Cache | Page::Recycle)
            || (!self.status.is_empty() && self.status != text("preferences-storage-clearing"))
        {
            return;
        }
        self.status_is_error = !matches!(
            feedback,
            Feedback::Done | Feedback::Cache(CacheReport { removed: Ok(_), .. })
        );
        self.status = match feedback {
            Feedback::Done => String::new(),
            Feedback::Changed => text("preferences-storage-changed").into(),
            Feedback::Failed
            | Feedback::Cache(CacheReport {
                removed: Err(_), ..
            }) => text("preferences-storage-failed").into(),
            Feedback::HistoryUnsaved => text("preferences-storage-history-unsaved").into(),
            Feedback::Cache(CacheReport {
                removed: Ok((0, _)),
                ..
            }) => text("preferences-storage-temp-empty").into(),
            Feedback::Cache(CacheReport {
                removed: Ok((removed, freed)),
                ..
            }) => format(
                "preferences-storage-temp-cleared",
                &[
                    ("count", removed.to_string().into()),
                    ("size", format_bytes(freed).into()),
                ],
            ),
        };
    }
}

impl WindowHost {
    pub(super) unsafe fn request_storage_clear(&mut self, hwnd: HWND, hit: Hit) {
        if !self.state.can_clear_storage(hit) {
            return;
        }
        let action = match hit {
            Hit::CacheClear => Clear::Cache,
            Hit::RecycleClear => Clear::Library(Kind::RecycleBin),
            Hit::FavClear => Clear::Library(Kind::ReferenceLibrary),
            Hit::HistoryClear => Clear::History,
            _ => return,
        };
        self.state.storage.pending = Some(action);
        self.state.status_is_error = false;
        self.state.status = text("preferences-storage-clearing").into();
        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = PostMessageW(None, WM_NULL, WPARAM(0), LPARAM(0));
    }
}

impl Session {
    pub(in crate::desktop) fn take_storage_request(&mut self) -> Option<Request> {
        let state = &mut self.host.borrow_mut().state;
        Some(Request {
            action: state.storage.pending.take()?,
            root: state.draft.storage_stats.profile_dir.clone(),
            source: state.storage.source.clone(),
            revision: state.storage.revision,
        })
    }

    pub(in crate::desktop) fn applying(&self) -> bool {
        self.host.borrow().state.result.is_some()
    }

    #[cfg(test)]
    pub(in crate::desktop) fn storage_display(&self) -> (super::StorageStats, String) {
        (
            self.host.borrow().state.draft.storage_stats.clone(),
            self.host.borrow().state.status.clone(),
        )
    }

    #[cfg(test)]
    pub(in crate::desktop) unsafe fn storage_control(&self, action: Clear) -> (HWND, LPARAM, bool) {
        use windows::Win32::{Foundation::RECT, UI::WindowsAndMessaging::GetClientRect};
        let hit = match action {
            Clear::Cache => Hit::CacheClear,
            Clear::Library(Kind::RecycleBin) => Hit::RecycleClear,
            Clear::Library(Kind::ReferenceLibrary) => Hit::FavClear,
            Clear::History => Hit::HistoryClear,
        };
        let mut client = RECT::default();
        GetClientRect(self.hwnd, &mut client).unwrap();
        let state = &self.host.borrow().state;
        let layout =
            super::preferences_geometry::compute_layout(state, client, self.host.borrow().dpi);
        assert_eq!(layout.rows.len(), 4);
        let r = layout.rect_of(hit).unwrap();
        let x = (r.left + r.right) / 2;
        let y = (r.top + r.bottom) / 2;
        assert_eq!(layout.hit_test(x, y), Some(hit));
        (
            self.hwnd,
            LPARAM(((y << 16) | x) as isize),
            state.can_clear_storage(hit),
        )
    }

    pub(in crate::desktop) unsafe fn sync_storage(
        &mut self,
        source: Option<&Source>,
        revision: u64,
        history_count: usize,
        busy: bool,
        feedback: Option<Feedback>,
    ) {
        let state = &mut self.host.borrow_mut().state;
        let storage = &mut state.storage;
        let stats = &mut state.draft.storage_stats;
        let mut repaint =
            storage.busy != busy || feedback.is_some() || stats.history_count != history_count;
        storage.busy = busy;
        stats.history_count = history_count;
        let same = match (&storage.source, source) {
            (Some(a), Some(b)) => a.same_storage(b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            // Opening already inspected this exact source. Decode again only after replacement.
            if storage.revision.is_some() {
                (stats.recycle_count, stats.favorite_count) = library_counts(source);
                repaint = true;
            }
            storage.source = source.cloned();
        }
        storage.revision = Some(revision);
        if let Some(feedback) = feedback {
            state.storage_feedback(feedback);
        }
        if repaint && matches!(state.page, Page::Cache | Page::Recycle) {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
}
