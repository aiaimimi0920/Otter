//! Bind rendered translation to the same committed source and visibility gate as extension Surfaces.
use super::{
    canvas::Canvas,
    display_frame::Frame,
    extension_document::{Owner, Source},
    translation_bake_job::{Input, Outcome, Request},
    translation_blocks::Blocks,
    translation_export_bake::{Data, Frozen, Map},
    translation_overrides::{Mode, Table},
    State,
};
use crate::{crop_geometry::Rect, viewport::Point};
use std::sync::Arc;
use windows::{core::Result, Win32::Foundation::HWND};

pub(super) struct Layer {
    source: Source,
    pub(super) blocks: Arc<Blocks>,
    // Only the live, source-bound layer may retain unedited equation groups.
    pub(super) local_formulas: Option<Arc<serde_json::Value>>,
    pub(super) render: Frozen,
    pub(super) key_peek: bool,
    pub(super) toolbar_peek: bool,
    pub(super) editing: Option<usize>,
    pub(super) target: Option<usize>,
    pub(super) mode: Mode,
    active: bool,
}

impl Layer {
    pub(super) fn rebind(
        &self,
        source: &Canvas,
        copy: &Canvas,
        frame: Option<&Frame>,
    ) -> Option<Self> {
        self.current(source, frame).then(|| Self {
            source: Source::capture(copy, None),
            blocks: self.blocks.clone(),
            local_formulas: self.local_formulas.clone(),
            render: self.render.clone(),
            key_peek: self.key_peek,
            toolbar_peek: self.toolbar_peek,
            editing: self.editing,
            target: self.target,
            mode: self.mode,
            active: self.active,
        })
    }

    pub(super) fn prepare(
        canvas: &Canvas,
        document: &Owner,
        revision: u64,
        cached: Option<Self>,
        active: bool,
    ) -> Result<Prepared> {
        // A local commit retires the selectable Surface, not the other rows.
        // Keep their hit geometry in memory only: saved overrides deliberately
        // contain only changed rows. Never carry it across source revisions.
        if !active
            && cached.as_ref().is_some_and(|l| {
                l.blocks.ocr_only
                    && l.blocks.key.source_revision == revision
                    && document.translations.local_key() == Some(&l.blocks.key)
                    && l.source.matches(&canvas.editor, None)
            })
        {
            return Ok(Prepared::Ready(cached));
        }
        let cached = cached.filter(|l| {
            l.source.matches(&canvas.editor, None)
                && super::translation_blocks::source_key(&document.store, Some(revision)).as_ref()
                    == Some(&l.blocks.key)
        });
        if !active {
            return Ok(Prepared::Ready(cached.map(|mut layer| {
                layer.active = false;
                layer.editing = None;
                layer
            })));
        }
        let Some(image) = canvas.image.as_ref() else {
            return Ok(Prepared::Ready(None));
        };
        let size = (image.width, image.height);
        let visible = canvas.editor.annotation_frame().unwrap_or(Rect {
            x: 0.,
            y: 0.,
            width: f64::from(size.0),
            height: f64::from(size.1),
        });
        let map = Map::new(canvas.editor.raster_base_projection());
        let Some(blocks) = Blocks::read(&document.store, revision, size, map.pixel_region(visible))
        else {
            return Ok(Prepared::Ready(None));
        };
        let overrides = document.translations.load(&blocks.key);
        let mode = overrides.map(|o| o.mode()).unwrap_or_default();
        if let Some(mut old) = cached.filter(|l| l.mode == mode && *l.blocks == blocks) {
            old.active = true;
            old.editing = None;
            return Ok(Prepared::Ready(Some(old)));
        }
        let input = Input {
            image: image.clone(),
            blocks: Arc::new(blocks),
            map,
            table: document.translations.clone(),
        };
        if input.heavy() {
            return Ok(Prepared::Pending(Request {
                input,
                source: Source::capture(canvas, None),
                stamp: document.stamp(),
                outcome: Outcome::Initial,
            }));
        }
        let data = Data::prepare(&input.image, &input.blocks, map, overrides)?;
        Ok(Prepared::Ready(Some(Self::new(
            Source::capture(canvas, None),
            input.blocks,
            data,
            mode,
        ))))
    }

    pub(super) fn prepare_local_ocr(
        canvas: &Canvas,
        document: &Owner,
        revision: u64,
        cached: Option<Self>,
        digest: &str,
        payload: &serde_json::Value,
    ) -> Result<Prepared> {
        let Some(image) = canvas.image.as_ref() else {
            return Ok(Prepared::Ready(None));
        };
        let size = (image.width, image.height);
        let visible = canvas.editor.annotation_frame().unwrap_or(Rect {
            x: 0.,
            y: 0.,
            width: f64::from(size.0),
            height: f64::from(size.1),
        });
        let map = Map::new(canvas.editor.raster_base_projection());
        let Some(blocks) =
            Blocks::read_local_ocr(payload, digest, revision, size, map.pixel_region(visible))
        else {
            return Ok(Prepared::Ready(None));
        };
        let overrides = document.translations.load(&blocks.key);
        let mode = overrides.map(|o| o.mode()).unwrap_or_default();
        if let Some(mut old) = cached.filter(|l| {
            l.source.matches(&canvas.editor, None)
                && l.blocks.ocr_only
                && l.mode == mode
                && *l.blocks == blocks
        }) {
            old.active = true;
            old.editing = None;
            return Ok(Prepared::Ready(Some(old)));
        }
        let data = Data::prepare(image, &blocks, map, overrides)?;
        Ok(Prepared::Ready(Some(Self::new(
            Source::capture(canvas, None),
            Arc::new(blocks),
            data,
            mode,
        ))))
    }

    pub(super) fn has_edits(&self) -> bool {
        !self.blocks.ocr_only
            || self
                .render
                .0
                .blocks
                .iter()
                .enumerate()
                .any(|(i, r)| r.text != self.blocks.items[i].machine)
    }

    pub(super) fn has_blocks(&self) -> bool {
        !self.blocks.items.is_empty()
    }

    pub(super) fn new(source: Source, blocks: Arc<Blocks>, data: Data, mode: Mode) -> Self {
        Self {
            source,
            blocks,
            local_formulas: None,
            render: Frozen(Arc::new(data)),
            key_peek: false,
            toolbar_peek: false,
            editing: None,
            target: None,
            mode,
            active: true,
        }
    }

    pub(super) fn current(&self, canvas: &Canvas, frame: Option<&Frame>) -> bool {
        self.active
            && frame.is_none()
            && !canvas.display_waiting
            && canvas.minified.is_none()
            && self.source.matches(&canvas.editor, None)
    }

    pub(super) fn peek(&self) -> bool {
        self.key_peek || self.toolbar_peek
    }

    pub(super) fn hit(&self, viewport: crate::viewport::Viewport, point: Point) -> Option<usize> {
        let doc = viewport.image_point(point);
        let map = self.render.0.map;
        let xy = [
            (doc.x - map.origin[0]) / map.scale[0],
            (doc.y - map.origin[1]) / map.scale[1],
        ];
        self.render
            .0
            .blocks
            .iter()
            .rposition(|b| b.glyphs.occupied_rect().contains(xy))
    }

    pub(super) fn rect(&self, viewport: crate::viewport::Viewport, position: usize) -> [f32; 4] {
        let map = self.render.0.map;
        let rect = self.render.0.blocks[position].glyphs.occupied_rect();
        let origin = viewport.origin;
        let scale = viewport.scale;
        [
            origin.x + (map.origin[0] + rect.x as f32 * map.scale[0]) * scale,
            origin.y + (map.origin[1] + rect.y as f32 * map.scale[1]) * scale,
            origin.x + (map.origin[0] + rect.right() as f32 * map.scale[0]) * scale,
            origin.y + (map.origin[1] + rect.bottom() as f32 * map.scale[1]) * scale,
        ]
    }
}

pub(super) enum Prepared {
    Ready(Option<Layer>),
    Pending(Request),
}

pub(super) fn visible(canvas: &Canvas, frame: Option<&Frame>) -> Option<Frozen> {
    canvas
        .translation
        .as_ref()
        .filter(|layer| {
            layer.current(canvas, frame) && !canvas.crop_mode && !layer.peek() && layer.has_edits()
        })
        .map(|layer| layer.render.clone())
}

pub(super) unsafe fn redraw(hwnd: HWND, state: &State) -> Result<()> {
    super::extension_visuals::invalidate(hwnd);
    super::pin_window::stationary::refresh(hwnd, state)
}

/// Remote overrides retain their own undo stack. Local edits share the pin history cursor.
pub(super) unsafe fn change(
    hwnd: HWND,
    state: &State,
    action: impl FnOnce(&mut Table, &Blocks) -> bool,
) -> Result<()> {
    change_inline(hwnd, state, None, action)
}

pub(super) unsafe fn change_inline(
    hwnd: HWND,
    state: &State,
    draft: Option<(usize, Option<&otter_core::translation_inpaint::Patch>)>,
    action: impl FnOnce(&mut Table, &Blocks) -> bool,
) -> Result<()> {
    if !super::extension_overlay::current(state) {
        return Ok(());
    }
    let mut document = state.extension_document.borrow_mut();
    let mut canvas = state.canvas.borrow_mut();
    if !canvas
        .translation
        .as_ref()
        .is_some_and(|l| l.current(&canvas, None))
    {
        return Ok(());
    }
    let Some(layer) = canvas.translation.as_ref() else {
        return Ok(());
    };
    let old_mode = document
        .translations
        .load(&layer.blocks.key)
        .map(|r| r.mode())
        .unwrap_or_default();
    let mut table = document.translations.clone();
    if !action(&mut table, &layer.blocks) {
        return Ok(());
    }
    if layer.blocks.ocr_only {
        let image = canvas.image.as_ref().expect("bound static image");
        if !table.bind_local(&layer.blocks, [image.width, image.height]) {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_FAIL,
                "Local text edit exceeds the workspace limit",
            ));
        }
    }
    let overrides = table.load(&layer.blocks.key);
    let mode = overrides.map(|o| o.mode()).unwrap_or_default();
    let mut bake = state.extension_overlay.borrow_mut();
    bake.bake.revoke();
    let data = if mode == old_mode && !layer.blocks.ocr_only {
        layer.render.0.restyle(&layer.blocks, overrides)?
    } else if let Some((index, patch)) = draft.filter(|_| layer.blocks.ocr_only && mode == old_mode)
    {
        layer.render.0.edit_ocr(
            canvas.image.as_ref().expect("bound static image"),
            &layer.blocks,
            overrides,
            index,
            patch,
        )?
    } else {
        let input = Input {
            image: canvas.image.as_ref().expect("bound static image").clone(),
            blocks: layer.blocks.clone(),
            map: layer.render.0.map,
            table: table.clone(),
        };
        if input.heavy() && !layer.blocks.ocr_only {
            let request = Request {
                input,
                source: Source::capture(&canvas, None),
                stamp: document.stamp(),
                outcome: Outcome::Mode(layer.render.0.identity.clone()),
            };
            return bake.bake.submit(hwnd, request);
        }
        Data::prepare(&input.image, &input.blocks, input.map, overrides)?
    };
    drop(bake);
    if layer.blocks.ocr_only {
        let before = document.translations.clone();
        if !document
            .local_history
            .record(&mut canvas.editor, before, table.clone())
        {
            return Ok(());
        }
    }
    document.translation_changed(table);
    let layer = canvas.translation.as_mut().unwrap();
    layer.render = Frozen(Arc::new(data));
    layer.mode = mode;
    drop(canvas);
    drop(document);
    super::translation_hud::refresh(hwnd, state);
    redraw(hwnd, state)
}
