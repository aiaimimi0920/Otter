//! Fixed-size (`860 × 580` DIP) modeless Direct2D Loom-style Preferences window across all
//! tabs (`General`, `Shortcuts`, `Interactions`, `Naming`, `Cache`, `Network`, `About`).
//! Driven from `Application::run_loop` so screenshots, tray actions, and pins never block.
use super::pin_layer_tree_paint;
use crate::win_prelude::windowsandmessaging::*;
use std::sync::Arc;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE, VK_RETURN};

#[path = "preferences_graphite.rs"]
pub(in crate::desktop) mod graphite;
#[path = "preferences_actions.rs"]
mod preferences_actions;
#[path = "preferences_ai_vision.rs"]
mod preferences_ai_vision;
#[path = "preferences_beautify_modal.rs"]
mod preferences_beautify_modal;
#[path = "preferences_beautify_modal_layout.rs"]
mod preferences_beautify_modal_layout;
#[path = "preferences_beautify_modal_paint.rs"]
mod preferences_beautify_modal_paint;
#[path = "preferences_beautify_modal_presets.rs"]
mod preferences_beautify_modal_presets;
#[path = "preferences_dpi.rs"]
mod preferences_dpi;
#[path = "preferences_dropdown.rs"]
mod preferences_dropdown;
#[path = "preferences_focus.rs"]
mod preferences_focus;
#[path = "preferences_fullscreen.rs"]
mod preferences_fullscreen;
#[path = "preferences_geometry.rs"]
mod preferences_geometry;
#[path = "preferences_geometry_shortcuts.rs"]
mod preferences_geometry_shortcuts;
#[path = "preferences_interactions_tab.rs"]
mod preferences_interactions_tab;
#[path = "preferences_layout.rs"]
mod preferences_layout;
#[path = "preferences_paint.rs"]
mod preferences_paint;
#[path = "preferences_paint_shortcuts.rs"]
mod preferences_paint_shortcuts;
#[path = "preferences_paint_tabs.rs"]
mod preferences_paint_tabs;
#[path = "preferences_paint_tabs_extra.rs"]
mod preferences_paint_tabs_extra;
#[path = "preferences_paint_tabs_text.rs"]
mod preferences_paint_tabs_text;
#[path = "preferences_placement.rs"]
mod preferences_placement;
#[path = "preferences_quick_access.rs"]
mod preferences_quick_access;
#[path = "preferences_scroll.rs"]
mod preferences_scroll;
#[path = "preferences_selects.rs"]
mod preferences_selects;
#[path = "preferences_shortcuts_catalog.rs"]
mod preferences_shortcuts_catalog;
#[path = "preferences_storage.rs"]
pub(in crate::desktop) mod preferences_storage;
#[path = "preferences_theme.rs"]
mod preferences_theme;
#[path = "preferences_update.rs"]
mod preferences_update;
#[path = "preferences_vault.rs"]
mod preferences_vault;
#[path = "preferences_watermark_modal.rs"]
mod preferences_watermark_modal;
pub(in crate::desktop) use preferences_watermark_modal::Sheet as WatermarkSheet;
#[path = "preferences_watermark_modal_actions.rs"]
mod preferences_watermark_modal_actions;
#[path = "preferences_watermark_modal_layout.rs"]
mod preferences_watermark_modal_layout;
#[path = "preferences_watermark_modal_paint.rs"]
mod preferences_watermark_modal_paint;
#[path = "preferences_watermark_modal_text.rs"]
mod preferences_watermark_modal_text;
#[path = "preferences_window.rs"]
mod preferences_window;
#[path = "preferences_window_edits.rs"]
mod preferences_window_edits;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "watermark_sheet_window_tests.rs"]
pub(in crate::desktop) mod watermark_sheet_window_tests;

pub(in crate::desktop) use preferences_layout::{
    Draft, GeneralDraft, InteractionsDraft, Page, StorageStats,
};

pub(in crate::desktop) enum Poll {
    Open,
    Cancelled,
    Applied {
        before: Box<Draft>,
        next: Box<Draft>,
        startup: Option<crate::autostart::Snapshot>,
        source: Arc<crate::app_settings_document::Document>,
    },
}

pub(in crate::desktop) struct Session {
    hwnd: HWND,
    host: preferences_window::Host,
    beautify: Option<preferences_beautify_modal::Sheet>,
    watermark: Option<preferences_watermark_modal::Sheet>,
    before: Option<Box<Draft>>,
    startup: Option<crate::autostart::Snapshot>,
    source: Option<Arc<crate::app_settings_document::Document>>,
}

impl Session {
    pub(in crate::desktop) unsafe fn open(
        anchor_owner: HWND,
        page: Page,
        anchor: Option<POINT>,
        before: Draft,
        startup: Option<crate::autostart::Snapshot>,
        source: Arc<crate::app_settings_document::Document>,
        visible: bool,
    ) -> Option<Self> {
        let (hwnd, host) =
            preferences_window::create_window(anchor_owner, page, anchor, before.clone())?;
        if visible {
            let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
            let _ = SetForegroundWindow(hwnd);
            let _ = SetFocus(Some(hwnd));
        }
        Some(Self {
            hwnd,
            host,
            beautify: None,
            watermark: None,
            before: Some(Box::new(before)),
            startup,
            source: Some(source),
        })
    }

    pub(in crate::desktop) unsafe fn focus_page(&mut self, page: Page, visible: bool) {
        if let Some(sheet) = &self.beautify {
            if visible {
                sheet.focus();
            }
            return;
        }
        if let Some(sheet) = &self.watermark {
            if visible {
                sheet.focus();
            }
            return;
        }
        if IsWindow(Some(self.hwnd)).as_bool() {
            self.host.borrow_mut().key_hit = None;
            self.host.borrow_mut().switch_page(self.hwnd, page);
            if visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
    }

    pub(in crate::desktop) unsafe fn translate(&mut self, msg: &MSG) -> bool {
        if let Some(sheet) = self.beautify.as_mut() {
            return sheet.translate(msg);
        }
        if let Some(sheet) = self.watermark.as_mut() {
            return sheet.translate(msg);
        }
        if msg.message == WM_KEYDOWN
            && IsWindow(Some(self.hwnd)).as_bool()
            && (msg.hwnd == self.hwnd || IsChild(self.hwnd, msg.hwnd).as_bool())
            && self.host.borrow().state.armed_slot.is_none()
        {
            if self.host.borrow_mut().focus_key(self.hwnd, msg) {
                return true;
            }
            let vk = msg.wParam.0 as u16;
            if vk == VK_ESCAPE.0 {
                self.host.borrow_mut().state.cancel();
                return true;
            }
            if vk == VK_RETURN.0 {
                self.host.borrow_mut().handle_hit(
                    self.hwnd,
                    preferences_layout::Hit::Apply,
                    RECT::default(),
                );
                return true;
            }
            if self.host.borrow().state.page == Page::General
                && (vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_TAB.0
                    || self.host.borrow().picker.contains(&msg.hwnd))
            {
                return IsDialogMessageW(self.hwnd, msg).as_bool();
            }
        }
        false
    }

    pub(in crate::desktop) unsafe fn poll(&mut self) -> Poll {
        if self.beautify.as_ref().is_some_and(|s| s.is_done()) {
            let mut sheet = self.beautify.take().unwrap();
            if let Some((tpl, next_presets)) = sheet.take_result() {
                if !self.host.borrow().state.done
                    && IsWindow(Some(self.hwnd)).as_bool()
                    && next_presets != self.host.borrow().state.draft.general.beautify_presets
                {
                    self.host.borrow_mut().state.draft.general.beautify_template = Some(tpl);
                    self.host.borrow_mut().state.draft.general.beautify_presets = next_presets;
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            drop(sheet);
        }
        if self.watermark.as_ref().is_some_and(|s| s.is_done()) {
            let mut sheet = self.watermark.take().unwrap();
            if let Some(updated) = sheet.take_result() {
                if !self.host.borrow().state.done && IsWindow(Some(self.hwnd)).as_bool() {
                    self.host.borrow_mut().state.draft.watermark = updated;
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
            drop(sheet);
        }
        if self.beautify.is_none()
            && self.watermark.is_none()
            && IsWindow(Some(self.hwnd)).as_bool()
            && !self.host.borrow().state.done
        {
            let pending = self.host.borrow_mut().pending_popup.take();
            if let Some((hit, rc)) = pending {
                match hit {
                    preferences_layout::Hit::VaultBrowse => {
                        match preferences_vault::browse_folder(self.hwnd) {
                            Ok(Some(dir))
                                if IsWindow(Some(self.hwnd)).as_bool()
                                    && !self.host.borrow().state.done =>
                            {
                                let mut host = self.host.borrow_mut();
                                host.state.draft.runtime_prefs.vault_export.directory = dir.clone();
                                host.set_edit(preferences_layout::EditSlot::VaultDir, &dir);
                                let _ = InvalidateRect(Some(self.hwnd), None, false);
                            }
                            Err(_) if IsWindow(Some(self.hwnd)).as_bool() => {
                                super::modal_message::show(
                                    Some(self.hwnd),
                                    crate::ui_text::text("preferences-vault-browse-failed"),
                                    crate::ui_text::text("preferences-vault-browse-title"),
                                    MB_OK | MB_ICONWARNING,
                                );
                            }
                            _ => {}
                        }
                    }
                    preferences_layout::Hit::BeautifyConfig => {
                        let prefs = self.host.borrow().state.draft.general.clone();
                        self.beautify = preferences_beautify_modal::Sheet::open(
                            self.hwnd,
                            &prefs.beautify_presets,
                            prefs.theme,
                        );
                    }
                    preferences_layout::Hit::WmConfig => {
                        let mark = self.host.borrow().state.draft.watermark.clone();
                        let theme = self.host.borrow().state.draft.general.theme;
                        self.watermark =
                            preferences_watermark_modal::Sheet::open(self.hwnd, &mark, theme);
                    }
                    _ => {
                        if let Some(deferred) =
                            preferences_selects::run(self.hwnd, &self.host, hit, rc)
                        {
                            if IsWindow(Some(deferred.hwnd)).as_bool() {
                                let _ = TranslateMessage(&deferred);
                                DispatchMessageW(&deferred);
                            }
                        }
                    }
                }
            }
        }
        if !IsWindow(Some(self.hwnd)).as_bool() || self.host.borrow().state.done {
            self.beautify = None;
            self.watermark = None;
            let result = if IsWindow(Some(self.hwnd)).as_bool() {
                self.host.borrow_mut().state.result.take()
            } else {
                None
            };
            return match (result, self.before.take(), self.source.take()) {
                (Some(next), Some(before), Some(source)) => Poll::Applied {
                    before,
                    next: Box::new(next),
                    startup: self.startup.take(),
                    source,
                },
                _ => Poll::Cancelled,
            };
        }
        Poll::Open
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.beautify = None;
        self.watermark = None;
        unsafe {
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_lifecycle_tests.rs"]
mod lifecycle;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_dialog_tests.rs"]
mod tests;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_interactions_tests.rs"]
mod interactions_tests;

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "preferences_w36_tests.rs"]
mod w36_tests;
