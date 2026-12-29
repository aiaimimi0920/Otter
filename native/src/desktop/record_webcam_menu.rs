//! Camera operations are opt-in. Merely opening the settings does not probe or
//! start a device; the modeless HUD polls one bounded enumeration at a time.
use super::*;
use otter_core::channel::{sync_channel, Receiver, TryRecvError};
use otter_core::record_webcam_pip::{PipShape, PipSize};
use otter_media::record_webcam_capture::{
    list_video_devices, preferred_video_device, WebcamDeviceInfo, WebcamSession,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop::record_entry::hud) enum Action {
    Toggle,
    Shape(PipShape),
    Size(PipSize),
    Mirror,
    List,
    Select(usize),
    Back,
    Page(bool),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Intent {
    Enable,
    Choose,
}

type Probe = Receiver<io::Result<Vec<WebcamDeviceInfo>>>;

#[derive(Default)]
pub(in crate::desktop::record_entry::hud) struct Devices {
    pending: RefCell<Option<Probe>>,
    intent: Cell<Option<Intent>>,
    failed: Cell<bool>,
    choices: RefCell<Option<Vec<WebcamDeviceInfo>>>,
    offset: Cell<usize>,
}

impl Devices {
    pub(super) fn disconnected(&self) {
        self.failed.set(true);
    }

    pub(in crate::desktop::record_entry::hud) fn dismiss(&self) {
        if self.intent.get() == Some(Intent::Choose) {
            self.intent.set(None);
        }
        self.choices.take();
        self.offset.set(0);
    }

    pub(super) fn cancel(&self) {
        self.dismiss();
        self.intent.set(None);
        self.pending.take();
    }

    pub(in crate::desktop::record_entry::hud) fn label(&self, s: &Hud) -> String {
        if self.intent.get().is_some() {
            return "…".to_owned();
        }
        if self.failed.get() {
            return ui_text::text("record-webcam-none").to_owned();
        }
        s.ui.webcam_device.borrow().as_ref().map_or_else(
            || ui_text::text("record-hud-default-device").to_owned(),
            |d| d.friendly_name.clone(),
        )
    }

    pub(in crate::desktop::record_entry::hud) fn list(
        &self,
        s: &Hud,
    ) -> Option<(usize, Vec<(usize, String, bool)>, usize)> {
        let hold = self.choices.borrow();
        let choices = hold.as_ref()?;
        let start = self.offset.get();
        let selected = s.ui.webcam_device.borrow();
        let items = choices
            .iter()
            .enumerate()
            .skip(start)
            .take(4)
            .map(|(i, d)| {
                (
                    i,
                    d.friendly_name.clone(),
                    selected.as_ref().is_some_and(|v| v.same_device(d)),
                )
            })
            .collect();
        Some((start, items, choices.len()))
    }

    fn request(&self, intent: Intent) {
        self.dismiss();
        self.intent.set(Some(intent));
        self.failed.set(false);
        if self.pending.borrow().is_some() {
            return;
        }
        let (send, recv) = sync_channel(1);
        // A stalled driver cannot hold up shutdown or accumulate one thread per click.
        static PROBE: Mutex<()> = Mutex::new(());
        if otter_core::unwind::spawn_named("otter-camera-list", move || {
            let result = match PROBE.try_lock() {
                Ok(_guard) => list_video_devices(),
                Err(_) => Err(io::Error::other("camera enumeration busy")),
            };
            let _ = send.send(result);
        })
        .is_ok()
        {
            self.pending.replace(Some(recv));
        } else {
            self.intent.set(None);
            self.failed.set(true);
        }
    }
}

fn can_configure(h: HWND, s: &Hud) -> bool {
    (unsafe { IsWindow(Some(h)).as_bool() })
        && s.ui.interactive.get()
        && !s.closing.get()
        && !s.flags.finish.load(Ordering::Acquire)
}

pub(in crate::desktop::record_entry::hud) unsafe fn stop_webcam(h: HWND, s: &Hud) {
    drop(s.ui.webcam_session.take());
    drop(s.ui.webcam_preview.take());
    s.flags.webcam_frame.set_active(false);
    s.flags.webcam_frame.clear();
    sync_excluded_hwnds(h, s);
    modal_shell::present_atomic(h);
    popup::refresh(s);
}

unsafe fn start_webcam(h: HWND, s: &Hud, device: WebcamDeviceInfo) -> Result<()> {
    hints::protected(h)?;
    stop_webcam(h, s);
    if !can_configure(h, s) {
        return Ok(());
    }
    let preview = webcam_preview::WebcamPreview::spawn(h, s.active_rect(), s.flags.clone())?;
    let session =
        WebcamSession::start(device.clone(), s.flags.webcam_frame.clone()).map_err(fail)?;
    s.ui.webcam_device.replace(Some(device));
    s.ui.webcam_session.replace(Some(session));
    s.ui.webcam_preview.replace(Some(std::rc::Rc::new(preview)));
    sync_excluded_hwnds(h, s);
    modal_shell::present_atomic(h);
    Ok(())
}

pub(super) unsafe fn poll(h: HWND, s: &Hud) {
    let cam = &s.ui.camera;
    let result = cam.pending.borrow().as_ref().map(Receiver::try_recv);
    let devices = match result {
        None | Some(Err(TryRecvError::Empty)) => return,
        Some(Ok(Ok(list))) => list,
        _ => Vec::new(),
    };
    cam.pending.take();
    let Some(intent) = cam.intent.take() else {
        return;
    };
    if !can_configure(h, s) {
        return;
    }
    cam.failed.set(devices.is_empty());
    if !devices.is_empty() {
        match intent {
            Intent::Enable => {
                let device = preferred_video_device(devices, s.ui.webcam_device.borrow().as_ref());
                cam.failed
                    .set(!device.is_some_and(|device| start_webcam(h, s, device).is_ok()));
            }
            Intent::Choose => {
                cam.choices.replace(Some(devices));
            }
        }
    }
    popup::refresh(s);
}

pub(in crate::desktop::record_entry::hud) unsafe fn apply(
    h: HWND,
    s: &Hud,
    action: Action,
) -> Result<()> {
    if !can_configure(h, s) {
        return Ok(());
    }
    hints::protected(h)?;
    let cam = &s.ui.camera;
    match action {
        Action::Toggle
            if s.flags.webcam_frame.is_active() || s.ui.webcam_session.borrow().is_some() =>
        {
            stop_webcam(h, s)
        }
        Action::Toggle if cam.intent.get() == Some(Intent::Enable) => cam.intent.set(None),
        Action::Toggle => cam.request(Intent::Enable),
        Action::List => cam.request(Intent::Choose),
        Action::Back => cam.dismiss(),
        Action::Page(next) => {
            let offset = cam.offset.get();
            if next
                && cam
                    .choices
                    .borrow()
                    .as_ref()
                    .is_some_and(|v| offset + 4 < v.len())
            {
                cam.offset.set(offset + 4);
            } else if !next {
                cam.offset.set(offset.saturating_sub(4));
            }
        }
        Action::Select(i) => {
            let device = cam
                .choices
                .borrow()
                .as_ref()
                .and_then(|v| v.get(i).cloned());
            cam.dismiss();
            if let Some(d) = device {
                let same =
                    s.ui.webcam_device
                        .borrow()
                        .as_ref()
                        .is_some_and(|old| old.same_device(&d));
                if !same && s.flags.webcam_frame.is_active() {
                    cam.failed.set(start_webcam(h, s, d).is_err());
                } else {
                    s.ui.webcam_device.replace(Some(d));
                }
            }
        }
        Action::Shape(shape) => set_style(s, |st| st.shape = shape),
        Action::Size(size) => set_style(s, |st| st.size = size),
        Action::Mirror => set_style(s, |st| st.mirror = !st.mirror),
    }
    Ok(())
}

unsafe fn set_style(s: &Hud, f: impl FnOnce(&mut otter_core::record_webcam_pip::PipStyle)) {
    if let Ok(mut style) = s.flags.pip_style.lock() {
        f(&mut style);
    }
    let preview = s.ui.webcam_preview.borrow().clone();
    if let Some(prev) = preview {
        prev.sync_style();
    }
}

pub(in crate::desktop::record_entry::hud) unsafe fn handle_context_menu(
    h: HWND,
    s: &Hud,
    lp: LPARAM,
) -> Result<bool> {
    let cam = GetDlgItem(Some(h), layout::ID_WEBCAM_PIP)?;
    let (x, y) = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let mut rc = RECT::default();
    let hit = if x == -1 && y == -1 {
        windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() == cam
    } else {
        GetWindowRect(cam, &mut rc).is_ok() && PtInRect(&rc, POINT { x, y }).as_bool()
    };
    if hit {
        popup::toggle(h, s, popup::Panel::Webcam);
    }
    Ok(hit)
}
