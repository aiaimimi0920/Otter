//! Native EDIT child host, draft validation, and click hit dispatcher for `WindowHost`.
use super::{
    preferences_actions, preferences_beautify_modal,
    preferences_geometry::compute_layout,
    preferences_layout::{Draft, EditSlot, Hit, Page, UpdateUi, NAMING_CHIPS},
    preferences_selects,
    preferences_shortcuts_catalog::Category,
    preferences_watermark_modal,
    preferences_window::WindowHost,
};
use crate::ui_text::text;
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Graphics::Gdi::InvalidateRect,
        UI::{
            Controls::EM_SETCUEBANNER, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*,
        },
    },
};

// Keep nested modal dispatch out of handle_hit: the owner can paint, resize or close.
pub(super) unsafe fn configure(hwnd: HWND, host: *mut WindowHost, hit: Hit) {
    match hit {
        Hit::BeautifyConfig => {
            let cur = (*host).state.draft.general.beautify_template.clone();
            if let Some(tpl) = preferences_beautify_modal::configure(hwnd, cur.as_ref())
                .filter(|_| !(*host).state.done)
            {
                (*host).state.draft.general.beautify_template = Some(tpl);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        Hit::WmConfig => {
            let mut cur = (*host).state.draft.watermark.clone();
            cur.pattern = (*host).read_edit(EditSlot::WmPattern);
            if let Ok(v) = (*host).read_edit(EditSlot::WmSize).trim().parse() {
                cur.size = v;
            }
            if let Ok(v) = (*host).read_edit(EditSlot::WmOpacity).trim().parse() {
                cur.opacity = v;
            }
            if let Ok(v) = (*host).read_edit(EditSlot::WmAngle).trim().parse() {
                cur.angle = v;
            }
            if let (Ok(x), Ok(y)) = (
                (*host).read_edit(EditSlot::WmStepX).trim().parse(),
                (*host).read_edit(EditSlot::WmStepY).trim().parse(),
            ) {
                cur.step = [x, y];
            }
            if let Some(updated) =
                preferences_watermark_modal::configure(hwnd, &cur).filter(|_| !(*host).state.done)
            {
                (*host).state.draft.watermark = updated;
                (*host).sync_watermark_edits();
                (*host).sync_edits(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        _ => unreachable!(),
    }
}

impl WindowHost {
    pub(super) unsafe fn init_edits(&mut self, hwnd: HWND) {
        let d = &self.state.draft;
        let initials = [
            d.watermark.pattern.clone(),
            d.watermark.size.to_string(),
            d.watermark.opacity.to_string(),
            d.watermark.angle.to_string(),
            d.watermark.step[0].to_string(),
            d.watermark.step[1].to_string(),
            d.naming.sticker_save_pattern.clone(),
            d.naming.drag_export_pattern.clone(),
            d.naming.clipboard_file_pattern.clone(),
            d.naming.title_max_length.to_string(),
            d.runtime_prefs.proxy.address.clone(),
        ];
        for (i, &slot) in EditSlot::ALL.iter().enumerate() {
            let align = if slot.is_numeric() {
                ES_CENTER
            } else {
                ES_LEFT
            } as u32;
            let Ok(ctl) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                &HSTRING::from(initials[i].as_str()),
                WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32 | align),
                0,
                0,
                10,
                10,
                Some(hwnd),
                Some(HMENU(slot.id() as usize as _)),
                None,
                None,
            ) else {
                continue;
            };
            let font = if slot.is_numeric() || slot == EditSlot::NetAddress {
                self.fonts.mono
            } else {
                self.fonts.body
            };
            SendMessageW(
                ctl,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(0)),
            );
            SendMessageW(ctl, 0x00c5, Some(WPARAM(slot.max_chars())), Some(LPARAM(0)));
            if slot == EditSlot::NetAddress {
                let cue = HSTRING::from("127.0.0.1:7890");
                SendMessageW(
                    ctl,
                    EM_SETCUEBANNER,
                    Some(WPARAM(1)),
                    Some(LPARAM(cue.as_ptr() as isize)),
                );
            }
            self.edits[i] = ctl;
        }
        self.refresh_naming_preview();
        self.sync_edits(hwnd);
    }

    pub(super) unsafe fn read_edit(&self, slot: EditSlot) -> String {
        let ctl = self.edits[slot as usize];
        if ctl.is_invalid() {
            return String::new();
        }
        let mut buf = [0u16; 4098];
        let n = GetWindowTextW(ctl, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    pub(super) unsafe fn set_edit(&self, slot: EditSlot, value: &str) {
        let ctl = self.edits[slot as usize];
        if !ctl.is_invalid() {
            let _ = SetWindowTextW(ctl, &HSTRING::from(value));
        }
    }

    pub(super) unsafe fn sync_watermark_edits(&self) {
        let wm = &self.state.draft.watermark;
        self.set_edit(EditSlot::WmPattern, &wm.pattern);
        self.set_edit(EditSlot::WmSize, &wm.size.to_string());
        self.set_edit(EditSlot::WmOpacity, &wm.opacity.to_string());
        self.set_edit(EditSlot::WmAngle, &wm.angle.to_string());
        self.set_edit(EditSlot::WmStepX, &wm.step[0].to_string());
        self.set_edit(EditSlot::WmStepY, &wm.step[1].to_string());
    }

    pub(super) unsafe fn sync_naming_edits(&mut self) {
        self.syncing_naming = true;
        let n = self.state.draft.naming.clone();
        self.set_edit(EditSlot::NameSave, &n.sticker_save_pattern);
        self.set_edit(EditSlot::NameDrag, &n.drag_export_pattern);
        self.set_edit(EditSlot::NameClip, &n.clipboard_file_pattern);
        self.set_edit(EditSlot::NameTitleLen, &n.title_max_length.to_string());
        self.syncing_naming = false;
        self.refresh_naming_preview();
    }

    pub(super) unsafe fn refresh_naming_preview(&mut self) {
        let pat = self.read_edit(self.state.active_naming);
        let len = self.read_edit(EditSlot::NameTitleLen);
        self.state.naming_preview = preferences_actions::render_naming_preview(&pat, &len);
    }

    pub(super) unsafe fn sync_edits(&self, hwnd: HWND) {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let lay = compute_layout(&self.state, rc, self.dpi);
        for &slot in &EditSlot::ALL {
            let ctl = self.edits[slot as usize];
            if ctl.is_invalid() {
                continue;
            }
            if let Some(ep) = lay.edits.iter().find(|e| e.slot == slot && e.visible) {
                let er = ep.edit_rc;
                let _ = SetWindowPos(
                    ctl,
                    None,
                    er.left,
                    er.top,
                    (er.right - er.left).max(1),
                    (er.bottom - er.top).max(1),
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            } else {
                let _ = ShowWindow(ctl, SW_HIDE);
            }
        }
    }

    pub(super) unsafe fn parse_draft(&self) -> Result<Draft, Page> {
        let mut next = self.state.draft.clone();
        if next.watermark.enabled {
            next.watermark.pattern = self.read_edit(EditSlot::WmPattern);
            next.watermark.size = self
                .read_edit(EditSlot::WmSize)
                .trim()
                .parse()
                .map_err(|_| Page::General)?;
            next.watermark.opacity = self
                .read_edit(EditSlot::WmOpacity)
                .trim()
                .parse()
                .map_err(|_| Page::General)?;
            if next.watermark.position == 0 {
                next.watermark.angle = self
                    .read_edit(EditSlot::WmAngle)
                    .trim()
                    .parse()
                    .map_err(|_| Page::General)?;
                next.watermark.step = [
                    self.read_edit(EditSlot::WmStepX)
                        .trim()
                        .parse()
                        .map_err(|_| Page::General)?,
                    self.read_edit(EditSlot::WmStepY)
                        .trim()
                        .parse()
                        .map_err(|_| Page::General)?,
                ];
            }
        }
        if !next.watermark.valid() {
            return Err(Page::General);
        }
        next.naming.sticker_save_pattern = self.read_edit(EditSlot::NameSave);
        next.naming.drag_export_pattern = self.read_edit(EditSlot::NameDrag);
        next.naming.clipboard_file_pattern = self.read_edit(EditSlot::NameClip);
        next.naming.title_max_length = self
            .read_edit(EditSlot::NameTitleLen)
            .trim()
            .parse()
            .map_err(|_| Page::Naming)?;
        next.naming.validate().map_err(|_| Page::Naming)?;
        next.cache = next.cache.validate().map_err(|_| Page::Cache)?;
        next.recycle = next.recycle.validate().map_err(|_| Page::Recycle)?;
        next.shortcuts.validate().map_err(|_| Page::Shortcuts)?;
        next.runtime_prefs.proxy = self.proxy();
        next.runtime_prefs.validate().map_err(|_| Page::Network)?;
        Ok(next)
    }

    pub(super) unsafe fn switch_page(&mut self, hwnd: HWND, page: Page) {
        self.state.armed_slot = None;
        self.state.page = page;
        self.state.scroll = 0;
        self.state.status.clear();
        self.sync_edits(hwnd);
        if page == Page::About
            && self.state.draft.runtime_prefs.auto_update
            && !self.state.auto_checked
        {
            self.start_update(hwnd, None);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }

    pub(super) unsafe fn handle_hit(&mut self, hwnd: HWND, hit: Hit, hit_rc: RECT) {
        match hit {
            Hit::Tab(i) => {
                if let Some(&target) = Page::TABS.get(i) {
                    self.switch_page(hwnd, target);
                }
            }
            Hit::Close | Hit::Cancel => self.state.done = true,
            Hit::Apply => match self.parse_draft() {
                Ok(draft) => {
                    self.state.result = Some(draft);
                    self.state.done = true;
                }
                Err(err_page) => {
                    self.switch_page(hwnd, err_page);
                    self.state.status_is_error = true;
                    self.state.status = text("preferences-invalid").into();
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            },
            Hit::AutostartToggle => {
                if let Some(enabled) = &mut self.state.draft.general.autostart {
                    *enabled = !*enabled;
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::CloseToTrayToggle => {
                self.state.draft.runtime_prefs.close_to_tray =
                    !self.state.draft.runtime_prefs.close_to_tray;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::BeautifyToggle => {
                if let Some(tpl) = &mut self.state.draft.general.beautify_template {
                    tpl.enabled = !tpl.enabled;
                } else {
                    self.state.draft.general.beautify_template =
                        Some(preferences_beautify_modal::default_template());
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::WmToggle => {
                self.state.draft.watermark.enabled = !self.state.draft.watermark.enabled;
                if !self.state.draft.watermark.enabled {
                    self.state.scroll = 0;
                }
                self.sync_edits(hwnd);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::WmColorPick => {
                preferences_actions::pick_watermark_color(hwnd, &mut self.state);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::ShortcutCat(i) => {
                if let Some(&cat) = Category::ALL.get(i) {
                    self.state.shortcut_cat = cat;
                    self.state.armed_slot = None;
                    self.state.scroll = 0;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            Hit::ShortcutReset => {
                preferences_actions::reset_shortcuts(&mut self.state);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::ShortcutCell(slot) => {
                self.state.armed_slot = if self.state.armed_slot == Some(slot) {
                    None
                } else {
                    Some(slot)
                };
                self.state.status.clear();
                let _ = SetFocus(Some(hwnd));
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::RedactToggle => {
                let f = &mut self
                    .state
                    .draft
                    .interactions
                    .pin_interaction
                    .force_redaction;
                *f = !*f;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::OpacityLockToggle => {
                self.state.draft.interactions.opacity_floor_locked =
                    !self.state.draft.interactions.opacity_floor_locked;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::RulerSingleToggle => {
                self.state.draft.interactions.rulers.single =
                    !self.state.draft.interactions.rulers.single;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::NamingReset => {
                self.state.draft.naming = self.state.initial.naming.clone();
                self.state.naming_preset_idx =
                    preferences_selects::detect_naming_preset(&self.state.draft.naming);
                if self.state.naming_preset_idx == 0 {
                    self.state.custom_naming = self.state.draft.naming.clone();
                }
                self.sync_naming_edits();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::NamingChip(i) => {
                if let Some(&tok) = NAMING_CHIPS.get(i) {
                    let ctl = self.edits[self.state.active_naming as usize];
                    if !ctl.is_invalid() {
                        let wide = HSTRING::from(tok);
                        SendMessageW(
                            ctl,
                            0x00c2,
                            Some(WPARAM(1)),
                            Some(LPARAM(wide.as_ptr() as isize)),
                        );
                        self.refresh_naming_preview();
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            Hit::CacheClear => {
                if self.state.draft.storage_stats.temp_files > 0 {
                    self.clear_temp_cache(hwnd);
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            Hit::RecycleClear => {
                if self.state.draft.storage_stats.recycle_count > 0 {
                    self.state.draft.storage_clears.recycle =
                        !self.state.draft.storage_clears.recycle;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            Hit::FavClear => {
                if self.state.draft.storage_stats.favorite_count > 0 {
                    self.state.draft.storage_clears.favorites =
                        !self.state.draft.storage_clears.favorites;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            Hit::HistoryClear => {
                if self.state.draft.storage_stats.history_count > 0 {
                    self.state.draft.storage_clears.history =
                        !self.state.draft.storage_clears.history;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            Hit::AboutAutoUpdateToggle => {
                self.state.draft.runtime_prefs.auto_update =
                    !self.state.draft.runtime_prefs.auto_update;
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::AboutCheckUpdate | Hit::AboutRetryUpdate => {
                self.start_update(hwnd, None);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            Hit::AboutApplyUpdate => {
                if let UpdateUi::Available(info) = self.state.update.clone() {
                    self.start_update(hwnd, Some(info));
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            Hit::AboutOpenDir => preferences_actions::open_profile_dir(hwnd, &self.state),
            Hit::AboutGithub => preferences_actions::open_github(hwnd),
            Hit::BeautifyConfig
            | Hit::WmConfig
            | Hit::LangSelect
            | Hit::FullscreenSelect
            | Hit::WmPosSelect
            | Hit::ShortcutPresetSelect
            | Hit::DblClickSelect
            | Hit::RulerKindSelect
            | Hit::RulerVisSelect
            | Hit::NamingPresetSelect
            | Hit::CacheLimitSelect
            | Hit::CacheDaysSelect
            | Hit::RecycleLimitSelect
            | Hit::RecycleDaysSelect
            | Hit::NetModeSelect
            | Hit::NetProtoSelect
            | Hit::AboutLogSelect => {
                if self.menu.is_none() {
                    self.pending_popup = Some((hit, hit_rc));
                }
            }
            Hit::Scrollbar => {}
        }
    }
}
