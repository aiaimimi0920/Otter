//! Explicit animation egress. Never return the original once committed edits no longer match it.
use super::{
    context_menu::Menu, export::style::Snapshot, image::Image, pin_anim_input as input,
    pin_anim_player as player, State,
};
use otter_core::anim_playback_model::Speed;
pub(super) use otter_media::anim_sequence::Original;
use std::sync::atomic::AtomicBool;
use windows::core::{Error, Result, HSTRING};
use windows::Win32::Foundation::{E_ABORT, HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::Graphics::Imaging::{CLSID_WICImagingFactory, IWICImagingFactory};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, GetWindowLongPtrW, GetWindowRect, GWLP_USERDATA, HMENU,
    MENU_ITEM_FLAGS, MF_CHECKED, MF_POPUP, MF_STRING, MF_UNCHECKED,
};

const TOGGLE: usize = 0x2d20;
const PREV: usize = TOGGLE + 1;
const NEXT: usize = TOGGLE + 2;
const EXTRACT: usize = TOGGLE + 3;
const COPY: usize = TOGGLE + 4;
const RATE: usize = TOGGLE + 5;

pub(super) fn untouched(state: &State) -> Option<Original> {
    if !state.anim_active.get() {
        return None;
    }
    let anim = state.anim_pin.borrow();
    let session = anim.as_ref()?;
    let canvas = state.canvas.borrow();
    (session.control.playing
        && super::display_snapshot::settled(&canvas)
        && !canvas.crop_mode
        && state.inline_text.borrow().is_none()
        && !canvas.editor.has_edit_state()
        && canvas.editor.source_replaceable()
        && canvas.minified.is_none()
        && state.resolved_display.borrow().is_none()
        && (canvas.ruler.list.marks.is_empty()
            || canvas.ruler.list.visibility != otter_core::pixel_rulers::Visibility::Export)
        && canvas.normal_opacity == 1.0
        && canvas.frame_style == Default::default())
    .then(|| session.sequence.original())
}

pub(super) struct Still {
    image: Image,
    composed: Option<(crate::editor::Editor, Snapshot, f32)>,
    index: usize,
}

impl Still {
    pub(super) fn prepare(
        self,
        cancel: &AtomicBool,
    ) -> Result<super::open_image::PreparedDocument> {
        let stopped = crate::blur::cancel_check(cancel);
        if stopped() {
            return Err(Error::from(E_ABORT));
        }
        let image = if let Some((editor, style, opacity)) = self.composed {
            let wic: IWICImagingFactory =
                unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
            let flat = super::application::ComposedPinSource::from_snapshot(
                self.image, editor, style, opacity,
            )
            .flatten(cancel, &wic)?;
            Image {
                width: flat.width,
                height: flat.height,
                pixels: flat.pixels,
            }
        } else {
            self.image
        };
        let mut prepared =
            super::open_image::PreparedDocument::from_image_with_cancel(image, true, stopped)?;
        prepared.frame_name = Some(format!("Frame_{:02}", self.index + 1));
        Ok(prepared)
    }
}

pub(super) unsafe fn extract(hwnd: HWND, state: &State) {
    if !input::allowed(state) || !super::display_snapshot::ready(state) {
        return;
    }
    let Some(still) = snapshot(state) else { return };
    let Some(at) = position(hwnd, (still.image.width, still.image.height)) else {
        return;
    };
    if let Err(error) = super::open_job::start_positioned(
        hwnd,
        state,
        super::open_job::Input::AnimationFrame(Box::new(still)),
        true,
        Some((at, None)),
    ) {
        eprintln!("native-animation-extract: {error}");
    }
}

fn snapshot(state: &State) -> Option<Still> {
    let index = state.anim_pin.borrow().as_ref()?.control.index;
    let canvas = state.canvas.borrow();
    let (image, editor) = super::display_snapshot::capture(&canvas, None)?;
    let compose = canvas.editor.has_edit_state()
        || canvas.normal_opacity != 1.0
        || canvas.frame_style != Default::default()
        || (!canvas.ruler.list.marks.is_empty()
            && canvas.ruler.list.visibility == otter_core::pixel_rulers::Visibility::Export);
    Some(Still {
        image,
        index,
        composed: compose.then(|| (editor, Snapshot::capture(&canvas), canvas.normal_opacity)),
    })
}

unsafe fn position(hwnd: HWND, size: (u32, u32)) -> Option<POINT> {
    let mut bounds = RECT::default();
    GetWindowRect(hwnd, &mut bounds).ok()?;
    let dpi = GetDpiForWindow(hwnd).max(1);
    let offset = (24 * dpi).div_ceil(96) as i32;
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let x = bounds.left.saturating_add(offset);
    let y = bounds.top.saturating_add(offset);
    if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut mi).as_bool() {
        return Some(POINT { x, y });
    }
    let work = mi.rcWork;
    Some(POINT {
        x: x.clamp(work.left, (work.right - size.0 as i32).max(work.left)),
        y: y.clamp(work.top, (work.bottom - size.1 as i32).max(work.top)),
    })
}

unsafe fn label(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) -> Result<()> {
    AppendMenuW(menu, flags, id, &HSTRING::from(text))
}

pub(super) unsafe fn menu(menu: HMENU, state: &State) -> Result<()> {
    if !state.anim_active.get() {
        return Ok(());
    }
    let anim = state.anim_pin.borrow();
    let Some(s) = anim.as_ref() else {
        return Ok(());
    };
    let labels = crate::ui_text::text;
    let submenu = Menu(CreatePopupMenu()?);
    for (id, key) in [
        (
            TOGGLE,
            if s.control.playing {
                "pin-anim-pause"
            } else {
                "pin-anim-play"
            },
        ),
        (PREV, "pin-anim-prev"),
        (NEXT, "pin-anim-next"),
        (EXTRACT, "pin-anim-extract-pin"),
        (COPY, "pin-anim-copy-frame"),
    ] {
        label(submenu.0, MF_STRING, id, labels(key))?;
    }
    let rates = Menu(CreatePopupMenu()?);
    for (i, rate) in Speed::ALL.into_iter().enumerate() {
        let flags = MF_STRING
            | if rate == s.control.speed {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
        label(rates.0, flags, RATE + i, rate.label())?;
    }
    label(
        submenu.0,
        MF_POPUP,
        rates.0 .0 as usize,
        labels("pin-anim-rate"),
    )?;
    std::mem::forget(rates);
    label(
        menu,
        MF_POPUP,
        submenu.0 .0 as usize,
        labels("pin-anim-menu"),
    )?;
    std::mem::forget(submenu);
    Ok(())
}

pub(super) unsafe fn command(hwnd: HWND, state: &State, cmd: usize) -> bool {
    if !(TOGGLE..RATE + Speed::ALL.len()).contains(&cmd) {
        return false;
    }
    if !input::allowed(state) {
        return true;
    }
    let control = state.anim_pin.borrow().as_ref().unwrap().requested();
    match cmd {
        TOGGLE => player::update(hwnd, state, Some(!control.playing), None),
        PREV => input::step(hwnd, state, control.step(-1), true),
        NEXT => input::step(hwnd, state, control.step(1), false),
        EXTRACT => extract(hwnd, state),
        COPY => super::copy_job::start_static_frame(hwnd, state),
        _ => player::update(hwnd, state, None, Some(Speed::ALL[cmd - RATE])),
    }
    true
}

pub(in crate::desktop) unsafe fn open_recording(
    hwnd: HWND,
    path: std::path::PathBuf,
) -> Result<()> {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
    let state = ptr
        .as_ref()
        .filter(|s| s.lifetime.owns(hwnd))
        .ok_or_else(|| Error::from(E_ABORT))?;
    if state.file_dialog.get() || state.modals.blocked() || state.open_job.borrow().is_some() {
        return Err(Error::from(E_ABORT));
    }
    super::open_job::start_destination(hwnd, state, super::open_job::Input::File(path), true)
}
