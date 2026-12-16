//! STA-owned OLE destinations. One bounded decoder per hover; no application
//! borrow is kept across Shell calls or the nested DoDragDrop message pump.
use super::*;
use crate::{
    desktop::{
        self,
        application::pin_layer_actions::{payload, preview},
    },
    editor::scene_tree::LayerClipboardPayload as Payload,
};
use std::{
    rc::{Rc, Weak},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
};
use windows::{
    core::{implement, Ref},
    Win32::System::{Com::*, Ole::*, SystemServices::*},
};

const REGISTERED: windows::core::PCWSTR = w!("Otter.Layer.OleTarget");
pub(in crate::desktop) unsafe fn registered(h: HWND) -> bool {
    !GetPropW(h, REGISTERED).is_invalid()
}
pub(in crate::desktop) unsafe fn attach(h: HWND, owner: HWND) {
    if registered(h) {
        return;
    }
    let result = (|| -> Result<()> {
        OleInitialize(None)?;
        let target = make(h, owner);
        if let Err(e) = RegisterDragDrop(h, &target) {
            OleUninitialize();
            return Err(e);
        }
        if let Err(e) = SetPropW(h, REGISTERED, Some(HANDLE(1usize as _))) {
            let _ = RevokeDragDrop(h);
            OleUninitialize();
            return Err(e);
        }
        Ok(())
    })();
    if let Err(e) = result {
        eprintln!("native-drop-target: {e}");
        DragAcceptFiles(h, true);
    }
}
pub(in crate::desktop) unsafe fn revoke(h: HWND) {
    if registered(h) {
        let _ = RemovePropW(h, REGISTERED);
        leave(h);
        let _ = RevokeDragDrop(h);
        OleUninitialize();
    }
}

#[implement(IDropTarget)]
struct Target {
    hwnd: HWND,
    owner: HWND,
    life: Weak<()>,
}
pub(in crate::desktop) unsafe fn make(hwnd: HWND, owner: HWND) -> IDropTarget {
    let state = (GetWindowLongPtrW(owner, GWLP_USERDATA) as *const State).as_ref();
    Target {
        hwnd,
        owner,
        life: state.map(|s| s.lifetime.publication()).unwrap_or_default(),
    }
    .into()
}

struct Hover {
    hwnd: HWND,
    owner: HWND,
    life: Weak<()>,
    files: Vec<PathBuf>,
    internal: Option<UnitId>,
    stop: Arc<AtomicBool>,
    rx: Option<mpsc::Receiver<Result<Payload>>>,
    payload: Option<Rc<Payload>>,
    point: Option<POINT>,
    timer: usize,
    layers: bool,
}
impl Drop for Hover {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        unsafe {
            if self.timer != 0 {
                let _ = KillTimer(None, self.timer);
            }
            preview::cancel(self.hwnd);
        }
    }
}
thread_local! { static HOVER:RefCell<Option<Hover>>=const{RefCell::new(None)}; }
fn leave(hwnd: HWND) {
    drop(HOVER.with_borrow_mut(|s| s.take_if(|h| h.hwnd == hwnd)));
}
unsafe extern "system" fn tick(_: HWND, _: u32, id: usize, _: u32) {
    let _ = std::panic::catch_unwind(|| {
        let Some(mut hover) = HOVER.with_borrow_mut(|s| s.take_if(|h| h.timer == id)) else {
            return;
        };
        if hover.life.upgrade().is_some() {
            hover.paint();
            HOVER.replace(Some(hover));
        }
    });
}

impl Hover {
    unsafe fn state(&self) -> Option<&State> {
        self.life.upgrade()?;
        let s = (GetWindowLongPtrW(self.owner, GWLP_USERDATA) as *const State).as_ref()?;
        (s.lifetime.owns(self.owner)
            && (self.hwnd == self.owner
                || s.pin_settings
                    .try_borrow()
                    .is_ok_and(|p| p.contains_panel(self.hwnd))))
        .then_some(s)
    }
    unsafe fn start(&mut self) {
        if self.internal.is_some() || self.payload.is_some() || self.rx.is_some() {
            return;
        }
        let Some(permit) = crate::edit_worker_budget::Permit::acquire_output() else {
            return;
        };
        let files = self.files.clone();
        let stop = self.stop.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        if std::thread::Builder::new()
            .name("otter-drop-preview".into())
            .spawn(move || {
                let _permit = permit;
                let _ = tx.send(payload::decode(files, &stop));
            })
            .is_ok()
        {
            self.rx = Some(rx);
            self.timer = SetTimer(None, 0, 16, Some(tick));
        }
    }
    unsafe fn paint(&mut self) {
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return,
                Ok(Ok(p)) => self.payload = Some(Rc::new(p)),
                _ => {}
            }
            if self.timer != 0 {
                let _ = KillTimer(None, self.timer);
                self.timer = 0;
            }
            // Keep the receiver as a one-shot marker on failure; never retry disk I/O on DragOver.
        }
        if self.layers {
            if let (Some(s), Some(p)) = (self.state(), &self.payload) {
                if preview::incoming(self.hwnd, self.owner, s, p, self.point, None).is_ok() {
                    return;
                }
            }
        }
        preview::cancel(self.hwnd);
    }
    unsafe fn update(
        &mut self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        commit: bool,
    ) -> Result<bool> {
        let panel = self.hwnd != self.owner;
        self.point = (!panel).then_some(POINT { x: pt.x, y: pt.y });
        self.layers = panel || keys.contains(MK_SHIFT) || self.internal.is_some();
        let Some(s) = self.state() else {
            return Ok(false);
        };
        if s.file_dialog.get()
            || s.modals.blocked()
            || s.session_end.paused()
            || s.canvas.try_borrow_mut().is_err()
            || self.internal.as_ref() == Some(&s.unit_id)
            || self.layers && !desktop::pin_egress_shortcuts::eligible(s)
        {
            preview::cancel(self.hwnd);
            return Ok(false);
        }
        if commit {
            preview::cancel(self.hwnd);
            if let Some(unit) = &self.internal {
                if internal_source(&self.files).as_ref() != Some(unit) {
                    return Ok(false);
                }
                enqueue(self.owner, s, Cmd::DropPin(unit.clone(), self.point));
            } else if self.layers {
                // Commit the exact decoded snapshot shown under the pointer. A
                // very fast drop without a completed preview uses normal import.
                let command = match self.payload.clone() {
                    Some(p) => Cmd::ImportReady(p, self.point),
                    None => Cmd::Import(self.files.clone(), self.point),
                };
                enqueue(self.owner, s, command);
            } else {
                open(self.owner, s, self.files.clone())?;
            }
        } else {
            if self.layers {
                self.start();
            }
            self.paint();
        }
        Ok(true)
    }
}

unsafe fn files(object: &IDataObject) -> Result<Vec<PathBuf>> {
    let mut medium = object.GetData(&desktop::drag_transport::data::format())?;
    let result = if medium.tymed == TYMED_HGLOBAL.0 as u32 && !medium.u.hGlobal.is_invalid() {
        read_paths(HDROP(medium.u.hGlobal.0))
    } else {
        Err(Error::from(E_INVALIDARG))
    };
    ReleaseStgMedium(&mut medium);
    result
}
impl Target_Impl {
    fn motion(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
        commit: bool,
    ) -> Result<()> {
        unsafe {
            let effect = effect.as_mut().ok_or_else(|| Error::from(E_POINTER))?;
            let allowed = effect.contains(DROPEFFECT_COPY);
            *effect = DROPEFFECT_NONE;
            let Some(mut h) = HOVER.with_borrow_mut(|s| s.take_if(|h| h.hwnd == self.hwnd)) else {
                return Ok(());
            };
            if allowed && h.update(keys, pt, commit)? {
                *effect = DROPEFFECT_COPY;
            }
            if !allowed {
                preview::cancel(self.hwnd);
            }
            if !commit && self.life.upgrade().is_some() {
                HOVER.replace(Some(h));
            }
            Ok(())
        }
    }
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        object: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        drop(HOVER.take());
        if let Ok(files) = object.ok().and_then(|o| unsafe { files(o) }) {
            let (internal, payload) = ACTIVE_PIN_OLE_SOURCE.with_borrow(|slot| {
                slot.as_ref()
                    .filter(|t| files.as_slice() == std::slice::from_ref(&t.path))
                    .map(|t| (Some(t.unit.clone()), t.payload.clone()))
                    .unwrap_or_default()
            });
            HOVER.replace(Some(Hover {
                hwnd: self.hwnd,
                owner: self.owner,
                life: self.life.clone(),
                files,
                internal,
                payload,
                stop: Arc::default(),
                rx: None,
                timer: 0,
                point: None,
                layers: false,
            }));
        }
        self.motion(keys, pt, effect, false)
    }
    fn DragOver(
        &self,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.motion(keys, pt, effect, false)
    }
    fn DragLeave(&self) -> Result<()> {
        leave(self.hwnd);
        Ok(())
    }
    fn Drop(
        &self,
        object: Ref<'_, IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let same = object
            .ok()
            .and_then(|o| unsafe { files(o) })
            .is_ok_and(|paths| HOVER.with_borrow(|s| s.as_ref().is_some_and(|h| h.files == paths)));
        if !same {
            leave(self.hwnd);
        }
        self.motion(keys, pt, effect, true)
    }
}
