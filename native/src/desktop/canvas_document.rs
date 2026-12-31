//! Own canvas initialization, shared factory lifetime and document replacement.
use super::*;
use crate::desktop::{render_surface, smoke_timing};
use std::rc::Rc;

thread_local! {
    static CANVAS_FACTORY: std::cell::RefCell<std::rc::Weak<ID2D1Factory>> =
        const { std::cell::RefCell::new(std::rc::Weak::new()) };
}

fn create_factory() -> Result<Rc<ID2D1Factory>> {
    smoke_timing::run("canvas-factory", || unsafe {
        D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
    })
    .map(Rc::new)
}

fn acquire_canvas_factory() -> Result<Rc<ID2D1Factory>> {
    CANVAS_FACTORY.with(|slot| {
        if let Some(existing) = slot.borrow().upgrade() {
            return Ok(existing);
        }
        let created = create_factory()?;
        *slot.borrow_mut() = Rc::downgrade(&created);
        Ok(created)
    })
}

impl Canvas {
    pub fn new(image: Option<Image>) -> Result<Self> {
        Self::with_factory(image, acquire_canvas_factory)
    }

    pub(super) fn new_zoom_preview() -> Result<Self> {
        // A shared D2D factory can keep full-source software uploads alive across
        // parked frames. Give the preview its own lifetime, not a factory per draw.
        Self::with_factory(None, create_factory)
    }

    fn with_factory(
        image: Option<Image>,
        factory: fn() -> Result<Rc<ID2D1Factory>>,
    ) -> Result<Self> {
        let editor = raster::editor(image.as_ref())?;
        let factory = factory()?;
        let applied_base = image.as_ref().map(|img| {
            (
                img.pixels.clone(),
                (img.width, img.height),
                crate::crop_geometry::Rect {
                    x: 0.0,
                    y: 0.0,
                    width: img.width as f64,
                    height: img.height as f64,
                },
            )
        });
        Ok(Self {
            live_pin: false,
            target: None,
            capture_warmup: None,
            creation_admission: Default::default(),
            recovery: Default::default(),
            primary: render_surface::Primary::SharedD3d11,
            compatibility_renderer: false,
            software_renderer: false,
            factory: (*factory).clone(),
            _shared_factory: factory,
            image,
            capture_source: None,
            live_naming: None,
            blur_ready: None,
            preset_blur: None,
            viewport: Viewport::default(),
            ruler: Default::default(),
            pixel_view: Default::default(),
            pixel_hover: Default::default(),
            palette_spotlight: None,
            callout_drag: None,
            text_box_drag: None,
            text_sample_armed: false,
            inline_callout: None,
            client_size: None,
            crop_mode: false,
            crop_strip: Default::default(),
            crop_pending: None,
            applied_crop: None,
            applied_base,
            crop_geometry: Default::default(),
            crop_drag: None,
            crop_reframe_delta: None,
            drag: None,
            draft_pointer: None,
            redaction_snap: None,
            highlighter_snap: None,
            motion_epoch: std::time::Instant::now(),
            message_clock: crate::message_clock::MessageClock::default(),
            last_pointer_time: 0.0,
            path_drag: None,
            erase_gesture: None,
            erase_pending: None,
            erase_display: None,
            erase_annotations_only: false,
            inpaint_draft: None,
            inpaint_hover: None,
            paints: 0,
            confirmed_paints: 0,
            editor,
            tool: Tool::Pan,
            selection_enabled: true,
            pinned: false,
            window_opacity: 1.0,
            normal_opacity: 1.0,
            show_lock_marks: false,
            source_link_color: None,
            frame_style: Default::default(),
            formula_pending: false,
            extension_views: None,
            translation: None,
            translation_preparing: false,
            minified: None,
            minified_source: None,
            minified_opacity: 0.9,
            minified_restore: None,
            selected: None,
            multi_selection: None,
            transform_own: false,
            move_axis: Default::default(),
            rotation_axis: Default::default(),
            scale_axis: Default::default(),
            rotation_drag: None,
            scale_drag: None,
            opacity_drag: None,
            layer_tree_edit: false,
            layer_canvas_drag: None,
            layer_preview: None,
            layer_edit_pending: None,
            scale_pending: None,
            scale_display_revision: None,
            selection_drag: None,
            marquee: None,
            selection_effect_preview: None,
            inline_text_hidden: None,
            display_waiting: false,
            group_preview: Vec::new(),
            group_translation: None,
            tool_profiles: crate::tool_profiles::ToolProfiles::default(),
            tool_profile_revision: 0,
        })
    }

    pub fn discard_device(&mut self) {
        self.target = None;
    }

    /// Accept only fully decoded images; the caller prepares discard confirmation and pin hit-region transactions.
    pub fn replace_image(&mut self, image: Image) -> Result<()> {
        let mut editor = raster::editor(Some(&image))?;
        editor.sync_default_spotlight_percent(self.editor.spotlight_percent());
        let style = self.editor.style();
        self.cancel_gesture();
        self.clear_scale_display();
        self.capture_warmup = None;
        self.discard_device();
        self.minified_source = None;
        self.capture_source = None;
        self.image = Some(image);
        self.crop_mode = false;
        self.crop_pending = None;
        self.applied_crop = None;
        self.crop_geometry = Default::default();
        self.applied_base = self.image.as_ref().map(|img| {
            (
                img.pixels.clone(),
                (img.width, img.height),
                crate::crop_geometry::Rect {
                    x: 0.0,
                    y: 0.0,
                    width: img.width as f64,
                    height: img.height as f64,
                },
            )
        });
        self.erase_display = None;
        self.blur_ready = None;
        self.selected = None;
        self.multi_selection = None;
        self.editor = editor;
        self.editor.set_style(style);
        self.viewport = Viewport::default();
        Ok(())
    }

    pub(in crate::desktop) fn record_applied_frame(&mut self) {
        self.applied_crop = self.editor.annotation_frame();
        self.applied_base = self.image.as_ref().map(|img| {
            let vis = self.applied_crop.unwrap_or(crate::crop_geometry::Rect {
                x: 0.0,
                y: 0.0,
                width: img.width as f64,
                height: img.height as f64,
            });
            (img.pixels.clone(), (img.width, img.height), vis)
        });
    }
}
