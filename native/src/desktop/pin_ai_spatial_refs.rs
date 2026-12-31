//! Dual-index reference items (`@rXXXX` permanent Unique ID + implicit `1..N` addition order),
//! cross-Pin spatial picker (`添加钉图` / `添加图层` with `Ctrl`-hold multi-select & `Ctrl`-keyup commit),
//! multi-file `添加图片` dialog, and live screen-rect resolution for `#ffd438` yellow hover highlight.
use crate::{
    ai_flow_contract::{unused_ref_uid, RefBinding, ReferenceEntry},
    desktop::{
        application::pin_layer_actions::capture_layer_payload, document_window::DocumentWindow,
        file_dialog, image::Image, pin_border_style, pin_palette_source::Source,
        transform_handle_layout, State,
    },
    editor::{scene_tree::SceneNodeId, PreparedPinLayers},
    loom_image_task::MAX_REFS,
    ui_text::text as tr,
    viewport::Point,
    workspace_id::UnitId,
};
use std::{os::windows::ffi::OsStringExt, path::PathBuf, sync::atomic::AtomicBool};
use windows::core::{w, HSTRING, PWSTR};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Com::*;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_DONTADDTORECENT, FOS_FILEMUSTEXIST,
    FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsWindowVisible};

#[derive(Clone, Debug)]
pub(in crate::desktop) enum RefSource {
    WholePin {
        unit_id: UnitId,
    },
    PinLayers {
        unit_id: UnitId,
        layer_ids: Vec<u64>,
        annotation_ids: Vec<String>,
    },
    LocalFile,
}

#[derive(Clone)]
pub(in crate::desktop) struct DraftRef {
    pub uid: String,
    pub label: String,
    pub source: RefSource,
    pub snapshot: Image,
    pub private: bool,
}

impl DraftRef {
    pub(in crate::desktop) fn to_entry(&self) -> ReferenceEntry {
        (
            RefBinding {
                uid: self.uid.clone(),
                label: self.label.clone(),
            },
            self.snapshot.clone(),
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desktop) enum PickMode {
    Pin,
    Layer,
}

pub(in crate::desktop) struct ActivePickSession {
    pub mode: PickMode,
    pub owner_hwnd: HWND,
    pub owner_unit: UnitId,
    pub pending_pins: Vec<UnitId>,
    pub pending_layers: Vec<(UnitId, Vec<SceneNodeId>)>,
}

impl ActivePickSession {
    pub(in crate::desktop) fn new(mode: PickMode, owner_hwnd: HWND, owner_unit: UnitId) -> Self {
        Self {
            mode,
            owner_hwnd,
            owner_unit,
            pending_pins: Vec::new(),
            pending_layers: Vec::new(),
        }
    }

    pub(in crate::desktop) fn has_selection(&self) -> bool {
        match self.mode {
            PickMode::Pin => !self.pending_pins.is_empty(),
            PickMode::Layer => self.pending_layers.iter().any(|(_, v)| !v.is_empty()),
        }
    }

    pub(in crate::desktop) fn toggle_pin(&mut self, unit_id: UnitId) {
        if let Some(pos) = self.pending_pins.iter().position(|u| *u == unit_id) {
            self.pending_pins.remove(pos);
        } else {
            self.pending_pins.push(unit_id);
        }
    }

    pub(in crate::desktop) fn toggle_layer(&mut self, unit_id: UnitId, node: SceneNodeId) {
        if matches!(node, SceneNodeId::Root) {
            return;
        }
        if let Some((_, list)) = self.pending_layers.iter_mut().find(|(u, _)| *u == unit_id) {
            if let Some(pos) = list.iter().position(|n| *n == node) {
                list.remove(pos);
            } else {
                list.push(node);
            }
            self.pending_layers.retain(|(_, v)| !v.is_empty());
        } else {
            self.pending_layers.push((unit_id, vec![node]));
        }
    }
}

pub(in crate::desktop) fn allocate_uid(seed: &mut u64, existing: &[DraftRef]) -> Option<String> {
    let entries: Vec<ReferenceEntry> = existing.iter().map(DraftRef::to_entry).collect();
    let uid = unused_ref_uid(*seed, &entries).ok()?;
    *seed = seed.wrapping_add(0x1379);
    Some(uid)
}

pub(in crate::desktop) fn capture_whole_pin_draft(
    doc: &DocumentWindow,
    pin_number: usize,
    seed: &mut u64,
    existing: &[DraftRef],
) -> Option<DraftRef> {
    if existing.len() >= MAX_REFS {
        return None;
    }
    let (source, _) = Source::capture_document(&doc.state)?;
    let stop = AtomicBool::new(false);
    let image = source.compose(&stop).ok()?;
    let uid = allocate_uid(seed, existing)?;
    let label = format!("{}{}", tr("pin-scene-root"), pin_number);
    Some(DraftRef {
        uid,
        label,
        source: RefSource::WholePin {
            unit_id: doc.state.unit_id.clone(),
        },
        snapshot: image,
        private: doc.state.force_redaction(),
    })
}

/// Capture 1..N `SceneNodeId`s belonging to `doc` in a single `添加图层` session into ONE composite
/// `Image` sharing ONE `@rXXXX` Unique ID.
pub(in crate::desktop) fn capture_pin_layers_draft(
    doc: &DocumentWindow,
    pin_number: usize,
    nodes: &[SceneNodeId],
    seed: &mut u64,
    existing: &[DraftRef],
) -> Option<DraftRef> {
    if nodes.is_empty() || existing.len() >= MAX_REFS {
        return None;
    }
    let payload = capture_layer_payload(&doc.state, nodes).ok()?;
    let stamp = doc.state.canvas.try_borrow().ok()?.editor.document_stamp();
    let base_name = tr("pin-layer-base");
    let (editor, stack) = payload.standalone(base_name).ok()?;
    let prepared = PreparedPinLayers::scene(
        stamp,
        editor,
        stack,
        crate::blur::cancel_check(&crate::blur::NEVER_CANCEL),
    )
    .ok()?;
    let preview = prepared.preview();
    let image = Image {
        width: preview.size.0,
        height: preview.size.1,
        pixels: preview.base.clone(),
    };
    let mut layer_ids = Vec::new();
    let mut annotation_ids = Vec::new();
    for n in nodes {
        match n {
            SceneNodeId::Layer(id) => layer_ids.push(*id),
            SceneNodeId::Annotation(aid) => annotation_ids.push(aid.clone()),
            SceneNodeId::Root => {}
        }
    }
    let uid = allocate_uid(seed, existing)?;
    let label = format!("{}{}·{}层", tr("pin-scene-root"), pin_number, nodes.len());
    Some(DraftRef {
        uid,
        label,
        source: RefSource::PinLayers {
            unit_id: doc.state.unit_id.clone(),
            layer_ids,
            annotation_ids,
        },
        snapshot: image,
        private: doc.state.force_redaction(),
    })
}

/// Resolve the topmost Layer or Annotation `SceneNodeId` hit at `screen_pt` on `doc`.
pub(in crate::desktop) unsafe fn hit_scene_node_on_pin(
    doc: &DocumentWindow,
    screen_pt: POINT,
) -> Option<SceneNodeId> {
    let hwnd = doc.window.0;
    let mut client = screen_pt;
    if !windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut client).as_bool() {
        return None;
    }
    let dpi = GetDpiForWindow(hwnd).max(96) as f32;
    let scale_dpi = dpi / 96.0;
    let c = doc.state.canvas.try_borrow().ok()?;
    let vp = c.viewport;
    if vp.scale <= 0.0 {
        return None;
    }
    let ix = (client.x as f32 / scale_dpi - vp.origin.x) / vp.scale;
    let iy = (client.y as f32 / scale_dpi - vp.origin.y) / vp.scale;

    // 1. Check annotation elements top-to-bottom (reverse draw order)
    for idx in (0..c.editor.elements().len()).rev() {
        if let Some(b) = transform_handle_layout::preview_bounds(&c, idx) {
            if ix >= b.low.x && ix <= b.high.x && iy >= b.low.y && iy <= b.high.y {
                return Some(SceneNodeId::Annotation(
                    c.editor.elements()[idx].annotation_id().to_owned(),
                ));
            }
        }
    }
    // 2. Check visible raster layers top-to-bottom (non-transparent pixel hit)
    if let Some(stack) = c.editor.pin_layers() {
        for layer in stack.layers.iter().rev() {
            if !layer.visible {
                continue;
            }
            let lx = ix.floor() as i32 - layer.offset.0;
            let ly = iy.floor() as i32 - layer.offset.1;
            if lx >= 0 && ly >= 0 && (lx as u32) < layer.size.0 && (ly as u32) < layer.size.1 {
                let a_idx = ((ly as u32 * layer.size.0 + lx as u32) as usize) * 4 + 3;
                if layer.pixels.get(a_idx).copied().unwrap_or(0) > 8 {
                    return Some(SceneNodeId::Layer(layer.id));
                }
            }
        }
        if let Some(first) = stack.layers.last() {
            return Some(SceneNodeId::Layer(first.id));
        }
    }
    Some(SceneNodeId::Layer(1))
}

/// Resolve live screen coordinates `(pin_outer_rect, sub_layer_rects)` for `#ffd438` yellow hover highlight.
pub(in crate::desktop) unsafe fn resolve_live_highlight_rects(
    docs: &[DocumentWindow],
    source: &RefSource,
) -> Option<(RECT, Vec<RECT>)> {
    let unit_id = match source {
        RefSource::WholePin { unit_id } | RefSource::PinLayers { unit_id, .. } => unit_id,
        RefSource::LocalFile => return None,
    };
    let doc = docs
        .iter()
        .find(|d| d.is_alive() && d.state.unit_id == *unit_id)?;
    let hwnd = doc.window.0;
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return None;
    }
    let dpi = GetDpiForWindow(hwnd).max(96);
    let mut win_rc = RECT::default();
    GetWindowRect(hwnd, &mut win_rc).ok()?;
    let outer = pin_border_style::outer_rect(hwnd, &doc.state, win_rc, dpi);

    let RefSource::PinLayers {
        layer_ids,
        annotation_ids,
        ..
    } = source
    else {
        return Some((outer, Vec::new()));
    };

    let mut sub_rects = Vec::new();
    if let Ok(c) = doc.state.canvas.try_borrow() {
        let vp = c.viewport;
        let s = dpi as f32 / 96.0;
        let to_screen = |low: Point, high: Point| -> Option<RECT> {
            let mut p0 = POINT {
                x: ((vp.origin.x + low.x * vp.scale) * s).round() as i32,
                y: ((vp.origin.y + low.y * vp.scale) * s).round() as i32,
            };
            let mut p1 = POINT {
                x: ((vp.origin.x + high.x * vp.scale) * s).round() as i32,
                y: ((vp.origin.y + high.y * vp.scale) * s).round() as i32,
            };
            if !ClientToScreen(hwnd, &mut p0).as_bool() || !ClientToScreen(hwnd, &mut p1).as_bool()
            {
                return None;
            }
            Some(RECT {
                left: p0.x.min(p1.x),
                top: p0.y.min(p1.y),
                right: p0.x.max(p1.x).max(p0.x.min(p1.x) + 4),
                bottom: p0.y.max(p1.y).max(p0.y.min(p1.y) + 4),
            })
        };

        for (idx, stroke) in c.editor.elements().iter().enumerate() {
            if annotation_ids
                .iter()
                .any(|aid| aid == stroke.annotation_id())
            {
                if let Some(b) = transform_handle_layout::preview_bounds(&c, idx) {
                    if let Some(sr) = to_screen(b.low, b.high) {
                        sub_rects.push(sr);
                    }
                }
            }
        }
        if let Some(stack) = c.editor.pin_layers() {
            for layer in &stack.layers {
                if layer_ids.contains(&layer.id) {
                    let low = Point {
                        x: layer.offset.0 as f32,
                        y: layer.offset.1 as f32,
                    };
                    let high = Point {
                        x: low.x + layer.size.0 as f32,
                        y: low.y + layer.size.1 as f32,
                    };
                    if let Some(sr) = to_screen(low, high) {
                        sub_rects.push(sr);
                    }
                }
            }
        }
    }
    Some((outer, sub_rects))
}

struct ComPath(PWSTR);
impl Drop for ComPath {
    fn drop(&mut self) {
        unsafe {
            CoTaskMemFree(Some(self.0 .0.cast()));
        }
    }
}

/// Open standard multi-select Windows file picker (`添加图片`) and decode up to `remaining_slots` local images.
pub(in crate::desktop) unsafe fn choose_local_reference_images(
    owner: HWND,
    state: &State,
    remaining_slots: usize,
) -> Vec<(String, Image)> {
    if remaining_slots == 0 {
        return Vec::new();
    }
    let Some(_guard) = file_dialog::Guard::begin(&state.file_dialog) else {
        return Vec::new();
    };
    let Ok(dialog) =
        CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
    else {
        return Vec::new();
    };
    let Ok(opts) = dialog.GetOptions() else {
        return Vec::new();
    };
    let _ = dialog.SetOptions(
        opts | FOS_ALLOWMULTISELECT
            | FOS_FORCEFILESYSTEM
            | FOS_FILEMUSTEXIST
            | FOS_PATHMUSTEXIST
            | FOS_NOCHANGEDIR
            | FOS_DONTADDTORECENT,
    );
    let _ = dialog.SetTitle(&HSTRING::from(tr("pin-ai-add-image")));
    let specs = [COMDLG_FILTERSPEC {
        pszName: w!("Images (*.png;*.jpg;*.jpeg;*.webp;*.bmp)"),
        pszSpec: w!("*.png;*.jpg;*.jpeg;*.webp;*.bmp"),
    }];
    let _ = dialog.SetFileTypes(&specs);
    if dialog.Show(Some(owner)).is_err() {
        return Vec::new();
    }
    let Ok(items) = dialog.GetResults() else {
        return Vec::new();
    };
    let count = items.GetCount().unwrap_or(0) as usize;
    let mut loaded = Vec::new();
    for i in 0..count {
        if loaded.len() >= remaining_slots {
            break;
        }
        let Ok(item) = items.GetItemAt(i as u32) else {
            continue;
        };
        let Ok(raw) = item.GetDisplayName(SIGDN_FILESYSPATH) else {
            continue;
        };
        let holder = ComPath(raw);
        if holder.0 .0.is_null() {
            continue;
        }
        let wide = holder.0.as_wide();
        if wide.is_empty() || wide.len() > 32767 {
            continue;
        }
        let path = PathBuf::from(std::ffi::OsString::from_wide(wide));
        if let Ok(img) = Image::open(&path) {
            let label = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "image.png".to_owned());
            loaded.push((label, img));
        }
    }
    loaded
}
