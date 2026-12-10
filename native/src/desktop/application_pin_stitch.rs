//! Capture only settled display snapshots at menu confirmation. Compose each
//! independently before the stitcher sees any pixels; publish one new pin.
use super::*;
use crate::{
    desktop::{display_snapshot, export, image::Image, open_job},
    editor::Editor,
    image_stitch::{Flat, Layout as Stitch, Options},
};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::{Graphics::Imaging::*, System::Com::*};
pub(super) const BASE: usize = 0x21d5;
#[path = "pin_stitch_dialog.rs"]
mod dialog;
const ACTIONS: [(Stitch, &str); 3] = [
    (Stitch::Horizontal, "pin-stitch-horizontal"),
    (Stitch::Vertical, "pin-stitch-vertical"),
    (Stitch::Grid, "pin-stitch-grid"),
];
pub(super) unsafe fn append(root: HMENU, count: usize) -> Result<()> {
    if !(2..=16).contains(&count) {
        return Ok(());
    }
    for (i, (_, key)) in ACTIONS.iter().enumerate() {
        AppendMenuW(
            root,
            MF_STRING,
            BASE + i,
            &HSTRING::from(crate::ui_text::text(key)),
        )?;
    }
    AppendMenuW(
        root,
        MF_STRING,
        BASE + ACTIONS.len(),
        &HSTRING::from(crate::ui_text::text("stitch-configure")),
    )
}
pub(super) fn handles(cmd: usize) -> bool {
    (BASE..=BASE + ACTIONS.len()).contains(&cmd)
}
pub(in crate::desktop) struct Source {
    image: Image,
    editor: Editor,
    style: export::style::Snapshot,
    opacity: f32,
}
impl Source {
    pub(in crate::desktop) fn from_snapshot(
        image: Image,
        editor: Editor,
        style: export::style::Snapshot,
        opacity: f32,
    ) -> Self {
        Self {
            image,
            editor,
            style,
            opacity,
        }
    }

    pub(super) fn capture(s: &State) -> Result<Self> {
        if !display_snapshot::ready(s) || s.pending_adoption.borrow().is_some() {
            return Err(stale());
        }
        let canvas = s.canvas.borrow();
        let frame = s.resolved_display.borrow();
        let (image, editor) =
            display_snapshot::output(&canvas, frame.as_ref()).ok_or_else(stale)?;
        Ok(Self {
            image,
            editor,
            style: export::style::Snapshot::capture_with_frame(&canvas, frame.as_ref()),
            opacity: canvas.normal_opacity,
        })
    }
}
pub(in crate::desktop) struct Job {
    sources: Vec<Source>,
    options: Options,
}
pub(super) unsafe fn start(
    app: &Application,
    anchor: &UnitId,
    selected: &[Target],
    cmd: usize,
) -> Result<()> {
    if !(2..=16).contains(&selected.len()) || !selected.iter().any(|t| &t.id == anchor) {
        return Err(stale());
    }
    let mut sources = Vec::with_capacity(selected.len());
    let mut stamps = Vec::new();
    for target in selected {
        if app.layout_target(&target.id).as_ref() != Some(target) {
            return Err(stale());
        }
        let doc = app
            .documents
            .iter()
            .find(|d| d.state.unit_id == target.id)
            .ok_or_else(stale)?;
        let s = &doc.state;
        let canvas = s.canvas.borrow();
        let frame = s.resolved_display.borrow();
        stamps.push(display_snapshot::Stamp::capture(&canvas, frame.as_ref()));
        sources.push(Source::capture(s)?);
    }
    let d = app
        .documents
        .iter()
        .find(|d| &d.state.unit_id == anchor)
        .ok_or_else(stale)?;
    let choice = if cmd == BASE + ACTIONS.len() {
        let identity = app.workspace.identity_stamp();
        let gate =
            crate::desktop::file_dialog::Guard::begin(&d.state.file_dialog).ok_or_else(stale)?;
        let choice = dialog::choose(d.window.0, selected.len())?;
        drop(gate);
        let Some(choice) = choice else { return Ok(()) };
        if !identity.matches(&app.workspace)
            || menu::Snapshot::capture(app, anchor).selected_targets() != selected
            || !selected.iter().zip(&stamps).all(|(t, stamp)| {
                app.documents
                    .iter()
                    .find(|doc| doc.state.unit_id == t.id)
                    .is_some_and(|doc| {
                        display_snapshot::ready(&doc.state)
                            && stamp.matches(
                                &doc.state.canvas.borrow(),
                                doc.state.resolved_display.borrow().as_ref(),
                            )
                    })
            })
        {
            return Err(stale());
        }
        choice
    } else {
        dialog::Choice {
            options: Options {
                layout: ACTIONS[cmd - BASE].0,
                fit: false,
                gap: 0,
            },
            destination: None,
        }
    };
    let job = Job {
        sources,
        options: choice.options,
    };
    if let Some(path) = choice.destination {
        if d.state.export.borrow().is_some() {
            return Err(failure("export-start-busy"));
        }
        crate::desktop::export_job::spawn(d.window.0, &d.state, move || {
            let _apt = crate::desktop::Apartment::new().map_err(|e| e.to_string())?;
            let stop = AtomicBool::new(false);
            let image = job.render(&stop).map_err(|e| e.to_string())?;
            let bytes = export::png_raw(&image, &stop).map_err(|e| e.to_string())?;
            let bytes = export::watermark::disk_png(bytes, &stop)?;
            crate::session_file_write::Staged::prepare_bytes(&path, bytes, &stop)
                .and_then(|s| s.commit_new(&stop))
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
        return Ok(());
    }
    open_job::start_destination(d.window.0, &d.state, open_job::Input::Stitch(job), true)
}
impl Source {
    pub(in crate::desktop) fn flatten(
        self,
        cancel: &AtomicBool,
        wic: &IWICImagingFactory,
    ) -> Result<Flat> {
        let stopped = || cancel.load(Ordering::Acquire);
        let source = self;
        if stopped() {
            return Err(Error::from(E_ABORT));
        }
        let composed = source.style.compose(
            &source.image,
            &source.editor,
            wic,
            source.opacity,
            crate::pixels::reserve,
        )?;
        let (mut width, mut height) = (0, 0);
        unsafe { composed.bitmap.GetSize(&mut width, &mut height)? };
        let count = crate::viewport::checked_image_bytes(width, height)
            .ok_or_else(|| Error::from(E_INVALIDARG))?;
        let mut lease = crate::pixels::reserve(count).ok_or_else(|| Error::from(E_OUTOFMEMORY))?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(count)
            .map_err(|_| Error::from(E_OUTOFMEMORY))?;
        if !lease.grow_to(bytes.capacity()) {
            return Err(Error::from(E_OUTOFMEMORY));
        }
        bytes.resize(count, 0);
        let stride = width * 4;
        let rows = (262144 / stride).max(1);
        for (i, strip) in bytes.chunks_mut((rows * stride) as usize).enumerate() {
            if stopped() {
                return Err(Error::from(E_ABORT));
            }
            let rect = WICRect {
                X: 0,
                Y: (i as u32 * rows) as i32,
                Width: width as i32,
                Height: (strip.len() / stride as usize) as i32,
            };
            unsafe { composed.bitmap.CopyPixels(&rect, stride, strip)? };
        }
        Ok(Flat {
            width,
            height,
            pixels: crate::pixels::Pixels::from_reserved(bytes, lease),
        })
    }
}
impl Job {
    pub(in crate::desktop) fn render(self, cancel: &AtomicBool) -> Result<Image> {
        let stopped = || cancel.load(Ordering::Acquire);
        let wic: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
        let mut flats = Vec::with_capacity(self.sources.len());
        for source in self.sources {
            flats.push(source.flatten(cancel, &wic)?);
        }
        let f = self.options.compose(&flats, stopped).map_err(|e| match e {
            crate::image_stitch::Failure::Budget => Error::from(E_OUTOFMEMORY),
            crate::image_stitch::Failure::Cancelled => Error::from(E_ABORT),
            crate::image_stitch::Failure::Invalid => Error::from(E_INVALIDARG),
        })?;
        Ok(Image {
            width: f.width,
            height: f.height,
            pixels: f.pixels,
        })
    }
}
