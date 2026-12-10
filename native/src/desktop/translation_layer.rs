//! Bind rendered translation to the same committed source and visibility gate as extension Surfaces.
use super::{
    canvas::Canvas,
    display_frame::Frame,
    extension_document::{Owner, Source},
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
    pub(super) render: Frozen,
    pub(super) key_peek: bool,
    pub(super) mouse_peek: bool,
    pub(super) editing: Option<usize>,
    pub(super) hover: Option<Point>,
    pub(super) opened: std::time::Instant,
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
            render: self.render.clone(),
            key_peek: self.key_peek,
            mouse_peek: self.mouse_peek,
            editing: self.editing,
            hover: self.hover,
            opened: self.opened,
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
    ) -> Result<Option<Self>> {
        let cached = cached.filter(|l| {
            l.source.matches(&canvas.editor, None)
                && super::translation_blocks::source_key(&document.store, Some(revision)).as_ref()
                    == Some(&l.blocks.key)
        });
        if !active {
            return Ok(cached.map(|mut layer| {
                layer.active = false;
                layer.editing = None;
                layer
            }));
        }
        let Some(image) = canvas.image.as_ref() else {
            return Ok(None);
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
            return Ok(None);
        };
        let overrides = document.translations.load(&blocks.key);
        let mode = overrides.map(|o| o.mode()).unwrap_or_default();
        if let Some(mut old) = cached.filter(|l| l.mode == mode && *l.blocks == blocks) {
            if !old.active {
                old.opened = std::time::Instant::now();
            }
            old.active = true;
            old.editing = None;
            return Ok(Some(old));
        }
        let data = Data::prepare(image, &blocks, map, overrides)?;
        Ok(Some(Self {
            source: Source::capture(canvas, None),
            blocks: Arc::new(blocks),
            render: Frozen(Arc::new(data)),
            key_peek: false,
            mouse_peek: false,
            editing: None,
            hover: None,
            opened: std::time::Instant::now(),
            mode,
            active,
        }))
    }

    pub(super) fn current(&self, canvas: &Canvas, frame: Option<&Frame>) -> bool {
        self.active
            && frame.is_none()
            && !canvas.display_waiting
            && canvas.minified.is_none()
            && self.source.matches(&canvas.editor, None)
    }

    pub(super) fn peek(&self) -> bool {
        self.key_peek || self.mouse_peek
    }

    pub(super) fn hit(&self, viewport: crate::viewport::Viewport, point: Point) -> Option<usize> {
        let doc = viewport.image_point(point);
        let map = self.render.0.map;
        let xy = [
            (doc.x - map.origin[0]) / map.scale[0],
            (doc.y - map.origin[1]) / map.scale[1],
        ];
        self.blocks.items.iter().rposition(|b| b.rect.contains(xy))
    }

    pub(super) fn rect(&self, viewport: crate::viewport::Viewport, position: usize) -> [f32; 4] {
        let map = self.render.0.map;
        let rect = self.blocks.items[position].rect;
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

pub(super) fn visible(canvas: &Canvas, frame: Option<&Frame>) -> Option<Frozen> {
    canvas
        .translation
        .as_ref()
        .filter(|layer| layer.current(canvas, frame) && !canvas.crop_mode && !layer.peek())
        .map(|layer| layer.render.clone())
}

pub(super) unsafe fn redraw(hwnd: HWND, state: &State) -> Result<()> {
    super::extension_visuals::invalidate(hwnd);
    super::pin_window::stationary::refresh(hwnd, state)
}

/// Publish all edit data together, without changing either attachment or editor history.
pub(super) unsafe fn change(
    hwnd: HWND,
    state: &State,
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
    let overrides = table.load(&layer.blocks.key);
    let data = if overrides.map(|r| r.mode()).unwrap_or(Mode::default()) == old_mode {
        layer.render.0.restyle(&layer.blocks, overrides)?
    } else {
        Data::prepare(
            canvas.image.as_ref().expect("bound static image"),
            &layer.blocks,
            layer.render.0.map,
            overrides,
        )?
    };
    let mode = overrides.map(|o| o.mode()).unwrap_or_default();
    document.translation_changed(table);
    let layer = canvas.translation.as_mut().unwrap();
    layer.render = Frozen(Arc::new(data));
    layer.mode = mode;
    drop(canvas);
    drop(document);
    redraw(hwnd, state)
}
