//! The visual draft and the last persisted template are compared, never written together by export.
use super::{
    beautify::{Controls, BACKGROUNDS},
    label, Panel,
};
use crate::{
    app_settings_document::{BeautifySavedTemplate, SavedHeader, SavedRatio},
    desktop::{
        application::appearance::{Receipt, Shared},
        export::source_resolution::beautify::Header,
    },
    ui_text::text,
};
use otter_core::beautify_layout::Ratio;
use windows::core::Result;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::GetDlgItem;

pub(super) const ID: i32 = 317;

#[derive(Default)]
pub(super) struct Button {
    pub profile: Option<Shared>,
    saving: Option<Receipt>,
    shown: Option<(&'static str, bool)>,
}
impl Button {
    pub(super) fn new(profile: Option<&Shared>) -> Self {
        Self {
            profile: profile.cloned(),
            ..Self::default()
        }
    }
    pub(super) fn active(&self) -> bool {
        self.profile
            .as_ref()
            .and_then(Shared::saved_template)
            .is_some()
    }
}

pub(super) fn initial(
    template: Option<(BeautifySavedTemplate, bool)>,
    presets: crate::app_settings_document::BeautifyPresets,
) -> Controls {
    let mut controls = Controls::default();
    controls.presets = presets;
    if let Some((t, balance)) = template {
        controls.auto_balance = balance;
        controls.enabled = t.enabled;
        controls.background = BACKGROUNDS
            .iter()
            .position(|&id| id == t.background)
            .expect("validated background");
        controls.ratio = match t.ratio {
            SavedRatio::Auto => Ratio::Auto,
            SavedRatio::Landscape => Ratio::Landscape,
            SavedRatio::Classic => Ratio::Classic,
            SavedRatio::Square => Ratio::Square,
            SavedRatio::Portrait => Ratio::Portrait,
        };
        controls.header = match t.header {
            SavedHeader::None => Header::None,
            SavedHeader::Mac => Header::Mac,
            SavedHeader::Windows => Header::Windows,
        };
        controls.padding = t.padding;
        controls.radius = t.radius;
        controls.strength = t.strength;
        controls.colors = t.colors;
    }
    controls
}

fn snapshot(c: &Controls) -> Option<(BeautifySavedTemplate, bool)> {
    let template = BeautifySavedTemplate {
        enabled: c.enabled,
        background: BACKGROUNDS[c.background].into(),
        ratio: match c.ratio {
            Ratio::Auto => SavedRatio::Auto,
            Ratio::Landscape => SavedRatio::Landscape,
            Ratio::Classic => SavedRatio::Classic,
            Ratio::Square => SavedRatio::Square,
            Ratio::Portrait => SavedRatio::Portrait,
            Ratio::Custom(..) => return None,
        },
        padding: c.padding,
        radius: c.radius,
        strength: c.strength,
        header: match c.header {
            Header::None => SavedHeader::None,
            Header::Mac => SavedHeader::Mac,
            Header::Windows => SavedHeader::Windows,
        },
        colors: c.colors,
    };
    Some((template, c.auto_balance))
}

pub(super) unsafe fn event(panel: &mut Panel, forget: bool) {
    let Some(profile) = panel.remember.profile.as_ref() else {
        return;
    };
    let saved = profile.saved_template();
    let draft = snapshot(&panel.beautify);
    if (forget && saved.is_none()) || draft.is_none() {
        return;
    }
    let next = if forget || saved == draft {
        None
    } else {
        draft
    };
    match profile.save_template(|doc| doc.set_export_beautify_memory(next)) {
        Ok(receipt) => {
            panel.remember.saving = Some(receipt);
            panel.custom_status = None;
        }
        Err(error) => {
            eprintln!("native-beautify-memory: {error}");
            panel.custom_status = Some(text("beautify-memory-failed").into());
        }
    }
}

pub(super) unsafe fn refresh(hwnd: HWND, panel: &mut Panel) -> Result<bool> {
    let profile = panel.remember.profile.as_ref();
    if let Some(receipt) = &panel.remember.saving {
        if let Some(result) = profile.and_then(|shared| receipt.poll(shared)) {
            panel.remember.saving = None;
            panel.custom_status = result.err().map(|_| text("beautify-memory-failed").into());
        }
    }
    let selected = profile.and_then(Shared::saved_template);
    let key = if panel.remember.saving.is_some() {
        "beautify-memory-saving"
    } else if let Some(template) = selected {
        if snapshot(&panel.beautify).as_ref() == Some(&template) {
            "beautify-remembered"
        } else {
            "beautify-update-default"
        }
    } else {
        "beautify-remember-default"
    };
    let visible = (key, profile.is_some_and(Shared::available));
    if panel.remember.shown != Some(visible) {
        panel.remember.shown = Some(visible);
        label(hwnd, ID, text(visible.0))?;
        let button = GetDlgItem(Some(hwnd), ID)?;
        let _ = EnableWindow(button, visible.1);
        let _ = InvalidateRect(Some(button), None, false);
    }
    Ok(panel.remember.saving.is_some())
}
