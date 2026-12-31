//! Workspace collaborative authority/visible views; not credentials, automatic-replay permits, or network-journal acknowledgement.
use super::{
    journal::Context,
    view::{Size, View},
    Code, Document, Objects, Route,
};
use crate::session_projection_scope::Scope;
use serde::Serialize;
use serde_json::{Map, Value};
#[path = "projection_edit_workspace_record.rs"]
mod record;
#[path = "projection_edit_workspace_resolution.rs"]
mod resolution;
pub const FIELD: &str = "otterNativeProjectionEdit";
pub const MAX_RECORD: usize = super::MAX_BYTES * 3;
pub const MAX_ENTRIES: usize = 64;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Source,
    Receiver,
}
otter_core::impl_json_enum! {
    for Role {
        "source" => Source,
        "receiver" => Receiver,
    }
}
#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Suspension {
    BasisChanged,
    UnsupportedLocal,
}
otter_core::impl_json_enum! {
    for Suspension {
        "basis_changed" => BasisChanged,
        "unsupported_local" => UnsupportedLocal,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    schema: String,
    context: Context,
    projection_id: String,
    route: Route,
    role: Role,
    document: Document,
    visible: Objects,
    conflict: Option<Code>,
    suspended: Option<Suspension>,
    layout: Layout,
}
otter_core::impl_json_object! {
    for Snapshot (deny_unknown) {
        req "schema" => schema: String,
        req "context" => context: Context,
        req "projectionId" => projection_id: String,
        req "route" => route: Route,
        req "role" => role: Role,
        req "document" => document: Document,
        req "visible" => visible: Objects,
        def "conflict" => conflict: Option<Code>,
        def "suspended" => suspended: Option<Suspension>,
        req "layout" => layout: Layout,
    }
}
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
struct Layout {
    width: f64,
    height: f64,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
}
otter_core::impl_json_object! {
    for Layout (deny_unknown) {
        req "width" => width: f64,
        req "height" => height: f64,
        req "scale" => scale: f32,
        req "offsetX" => offset_x: f32,
        req "offsetY" => offset_y: f32,
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Format,
    Identity,
    Limit,
    ContentChanged,
}
impl Snapshot {
    pub fn new(
        context: Context,
        projection_id: &str,
        route: Route,
        role: Role,
        document: Document,
        visible: &View,
        conflict: Option<Code>,
    ) -> Result<Self, Error> {
        if document.basis() != visible.basis() {
            return Err(Error::Identity);
        }
        let value = Self {
            schema: "neuro.otter.projection-edit-workspace.v1".into(),
            context,
            projection_id: projection_id.into(),
            route,
            role,
            document,
            visible: visible.basis_objects().clone(),
            conflict,
            suspended: None,
            layout: Layout {
                width: visible.size().width(),
                height: visible.size().height(),
                scale: 1.0,
                offset_x: 0.0,
                offset_y: 0.0,
            },
        };
        value.validate()?;
        Ok(value)
    }
    fn validate(&self) -> Result<(), Error> {
        if self.schema != "neuro.otter.projection-edit-workspace.v1"
            || !super::projection(&self.projection_id)
            || Context::new(
                self.context.scope(),
                self.context.unit(),
                self.context.origin(),
                self.context.device(),
            )
            .is_err()
        {
            return Err(Error::Identity);
        }
        self.document.validate().map_err(|_| Error::Format)?;
        // The actual-sized view fully validated visible already; no need for another fixed 1x1 copy.
        self.editor_view()?;
        self.to_view()?;
        if otter_core::json_utf8::to_vec(self).map_or(true, |v| v.len() > MAX_RECORD - 128) {
            return Err(Error::Limit);
        }
        Ok(())
    }
    pub fn belongs_to(&self, unit: &str, scope: Scope) -> bool {
        self.context.unit() == unit && self.context.scope() == scope
    }
    pub fn document(&self) -> &Document {
        &self.document
    }
    pub fn context(&self) -> &Context {
        &self.context
    }
    pub fn projection_id(&self) -> &str {
        &self.projection_id
    }
    pub fn route(&self) -> Route {
        self.route
    }
    pub fn role(&self) -> Role {
        self.role
    }
    pub fn conflict(&self) -> Option<Code> {
        self.conflict
    }
    /// Status-only comparison on an already validated snapshot, not a submit diff.
    pub(crate) fn visible_differs_from_authority(&self) -> bool {
        !self.visible.iter().eq(self
            .document
            .objects()
            .iter()
            .filter(|(_, object)| !object.value().is_null())
            .map(|(id, object)| (id, object.value())))
    }
    pub fn suspended(&self) -> Option<Suspension> {
        self.suspended
    }
    pub fn view(&self, size: Size) -> Result<View, Error> {
        View::from_basis(self.document.basis(), size, self.visible.clone())
            .map_err(|_| Error::Format)
    }
    pub fn editor_view(&self) -> Result<View, Error> {
        self.view(Size::new(self.layout.width, self.layout.height).map_err(|_| Error::Format)?)
    }
    pub fn to_view(&self) -> Result<crate::session_vector_write::Mapping, Error> {
        crate::session_vector_write::Mapping::from_components(
            self.layout.scale,
            crate::viewport::Point {
                x: self.layout.offset_x,
                y: self.layout.offset_y,
            },
        )
        .map_err(|_| Error::Format)
    }
    /// Initial attachment uses the same pixel-fit content box; View dimensions exclude letterboxing in the old logical box.
    pub fn in_editor_frame(&self, frame: crate::crop_geometry::Rect) -> Result<Self, Error> {
        if self.layout.width != frame.width || self.layout.height != frame.height {
            return Err(Error::Identity);
        }
        let mut value = self.clone();
        value.layout.scale = 1.0;
        value.layout.offset_x = -frame.x as f32;
        value.layout.offset_y = -frame.y as f32;
        value.validate()?;
        Ok(value)
    }
    /// Sources may have crop translation/beautify padding; View maps actual PNG per-axis density rather than guessing the whole Editor box.
    pub(crate) fn in_source_layout(&self, layout: super::source::Layout) -> Result<Self, Error> {
        if self.editor_view()?.size() != layout.size().map_err(|_| Error::Format)? {
            return Err(Error::Identity);
        }
        let (scale, offset) = layout.mapping().map_err(|_| Error::Format)?.components();
        let mut value = self.clone();
        value.layout.scale = scale;
        value.layout.offset_x = offset.x;
        value.layout.offset_y = offset.y;
        value.validate()?;
        Ok(value)
    }
    /// Inverse-map new canonical coordinates through this save mapping, then to original View reference space; 20DIP padding is not image scaling.
    pub fn for_save(&self, mapping: crate::session_vector_write::Mapping) -> Result<Self, Error> {
        let (scale, offset) = mapping
            .inverse()
            .map_err(|_| Error::Format)?
            .then(self.to_view()?)
            .map_err(|_| Error::Format)?
            .components();
        let mut value = self.clone();
        value.layout.scale = scale;
        value.layout.offset_x = offset.x;
        value.layout.offset_y = offset.y;
        value.validate()?;
        Ok(value)
    }
    pub fn with_view(&self, view: &View) -> Result<Self, Error> {
        if self.document.basis() != view.basis()
            || view.size()
                != Size::new(self.layout.width, self.layout.height).map_err(|_| Error::Format)?
        {
            return Err(Error::Identity);
        }
        let value = Self {
            visible: view.basis_objects().clone(),
            ..self.clone()
        };
        value.validate()?;
        Ok(value)
    }
    pub fn suspend(&self, reason: Suspension) -> Self {
        Self {
            suspended: Some(reason),
            ..self.clone()
        }
    }
    /// read acknowledges no network pending; advance only same-basis/session authority and always reread current local values.
    pub fn received(&self, document: Document, current: &View) -> Result<Self, Error> {
        if self.suspended.is_some() {
            return Err(Error::ContentChanged);
        }
        let observed =
            View::from_document(&self.document, current.size()).map_err(|_| Error::Format)?;
        let mut conflict = self.conflict;
        if self.role == Role::Receiver
            && document.mode() == super::Mode::OneWay
            && !observed
                .changes_to(current)
                .map_err(|_| Error::Format)?
                .is_empty()
        {
            conflict = conflict.or(Some(Code::ReadOnly));
        }
        let merged =
            super::view::reconcile(&self.document, &observed, &document, current, conflict)
                .map_err(|_| Error::Identity)?;
        let value = Self {
            document,
            visible: merged.visible().basis_objects().clone(),
            conflict: merged.conflict().map(|v| v.code()),
            ..self.clone()
        };
        value.validate()?;
        Ok(value)
    }
    /// Apply acknowledges only this request's actual 32 entries; current retains the rest/intervening edits without clearing local changes accidentally.
    pub(crate) fn applied(
        &self,
        document: Document,
        previous: &Document,
        acknowledged: &View,
        current: &View,
    ) -> Result<Self, Error> {
        if self.suspended.is_some() || document.follows(&self.document).is_err() {
            return Err(Error::ContentChanged);
        }
        let merged =
            super::view::reconcile(previous, acknowledged, &document, current, self.conflict)
                .map_err(|_| Error::Identity)?;
        let value = Self {
            document,
            visible: merged.visible().basis_objects().clone(),
            conflict: merged.conflict().map(|v| v.code()),
            ..self.clone()
        };
        value.validate()?;
        Ok(value)
    }
    /// Encoders call after writing all images/annotations; failure delivers no partial workspace candidates.
    pub fn install(&self, fields: &mut Map<String, Value>) -> Result<(), Error> {
        self.validate()?;
        record::install(self, fields)
    }
    /// Missing fields mean old ordinary workspaces; explicit null/corrupt records/identity or content mismatch never silently repairs.
    pub fn restore(
        window: &crate::session_window::Window<'_>,
        scope: Option<Scope>,
    ) -> Result<Option<Self>, Error> {
        let Some(raw) = window.otter_native_projection_edit else {
            return Ok(None);
        };
        let value = record::read(raw, window)?;
        value.validate()?;
        if !scope.is_some_and(|scope| value.belongs_to(&window.id, scope)) {
            return Err(Error::Identity);
        }
        Ok(Some(value))
    }
}

#[cfg(all(
    test,
    any(
        not(feature = "scoped-tests"),
        feature = "test-live",
        feature = "test-loom"
    )
))]
#[path = "projection_edit_workspace_tests.rs"]
mod tests;
