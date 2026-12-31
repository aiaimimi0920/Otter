//! Translation block commands revalidate the rendered generation after modal input and clipboard admission.
use super::{translation_export_bake::Frozen, translation_inline_edit, translation_layer, State};
use windows::core::{Result, HSTRING};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MF_ENABLED, MF_GRAYED, MF_STRING,
};

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Edit = 1,
    Copy = 2,
    Original = 3,
    Reset = 4,
    Undo = 5,
}

impl Action {
    const ALL: [Self; 5] = [
        Self::Edit,
        Self::Copy,
        Self::Original,
        Self::Reset,
        Self::Undo,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Edit => "translate-block-edit",
            Self::Copy => "translate-block-copy",
            Self::Original => "translate-block-copy-source",
            Self::Reset => "translate-block-reset",
            Self::Undo => "translate-block-undo",
        }
    }
}

pub(super) unsafe fn open(
    hwnd: HWND,
    state: &State,
    position: usize,
    generation: Frozen,
    point: POINT,
) {
    if let Err(error) = run(hwnd, state, position, generation, point) {
        eprintln!("native-translation-block-menu: {error}");
    }
}

unsafe fn run(
    hwnd: HWND,
    state: &State,
    position: usize,
    generation: Frozen,
    point: POINT,
) -> Result<()> {
    let active = || {
        if !state.lifetime.owns(hwnd)
            || state.pin_locked.get()
            || state.group_locked.get()
            || !super::extension_overlay::current(state)
        {
            return false;
        }
        let c = state.canvas.borrow();
        c.translation.as_ref().is_some_and(|l| {
            l.render == generation && l.current(&c, None) && !l.peek() && !c.crop_mode
        })
    };
    if !active() {
        return Ok(());
    }
    let (index, original, translation, changed, can_undo) = {
        let c = state.canvas.borrow();
        let layer = c.translation.as_ref().unwrap();
        let Some(block) = layer.blocks.items.get(position) else {
            return Ok(());
        };
        let doc = state.extension_document.borrow();
        let user = doc.translations.load(&layer.blocks.key);
        (
            block.index,
            block.source.clone(),
            generation.0.blocks[position].text.clone(),
            user.is_some_and(|o| o.edit(block.index).is_some()),
            user.is_some_and(|o| o.can_undo()),
        )
    };
    let menu = Menu(CreatePopupMenu()?);
    for action in Action::ALL {
        let enabled = match action {
            Action::Reset => changed,
            Action::Undo => can_undo,
            Action::Copy => !translation.is_empty(),
            _ => true,
        };
        AppendMenuW(
            menu.0,
            MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED },
            action as usize,
            &HSTRING::from(crate::ui_text::text(action.label())),
        )?;
    }
    let selected = super::popup_menu::track(hwnd, state, menu.0, point, active)?;
    let Some(action) = Action::ALL
        .into_iter()
        .find(|action| *action as usize == selected)
    else {
        return Ok(());
    };
    if action == Action::Copy && translation.is_empty() {
        return Ok(());
    }
    match action {
        Action::Edit => translation_inline_edit::begin(hwnd, state, position),
        Action::Copy | Action::Original => {
            let value = if action == Action::Copy {
                &translation
            } else {
                &original
            };
            super::clipboard::copy_extension_text_checked(hwnd, value, active)
        }
        Action::Reset => {
            translation_layer::change(hwnd, state, |t, b| t.change(&b.key, index, None))
        }
        Action::Undo => translation_layer::change(hwnd, state, |t, b| t.undo(&b.key)),
    }
}
