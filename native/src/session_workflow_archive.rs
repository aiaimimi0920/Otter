//! Archive-index candidates for published image references; no resource/session writes or document-revision advancement.
use super::{check, Error, Plan};
use serde_json::{value::RawValue, Map, Value};
use std::{borrow::Cow, collections::HashMap, sync::atomic::AtomicBool};

pub struct Asset<'a> {
    pub sticker_id: &'a str,
    pub src: &'a str,
    pub preview_src: Option<&'a str>,
}
/// Bind exact saved source content. Borrow JSON when parsing image references and original indexes, without allocating large unescaped strings.
struct Fields<'a> {
    stickers: Vec<Sticker<'a>>,
    workflow_asset_archive_index: Option<&'a RawValue>,
}
otter_core::impl_json_object! {
    for Fields<'a> (allow_unknown) {
        req "stickers" => stickers: Vec<Sticker<'a>> [with stickers],
        def "workflowAssetArchiveIndex" => workflow_asset_archive_index: Option<&'a RawValue>,
    }
}
pub(crate) struct Sticker<'a> {
    pub id: Cow<'a, str>,
    pub src: Cow<'a, str>,
    pub preview_src: Option<Cow<'a, str>>,
}
otter_core::impl_json_object! {
    for Sticker<'a> (allow_unknown) {
        req "id" => id: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        def "src" => src: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
        def "previewSrc" => preview_src: Option<Cow<'a, str>> [with crate::session_assets::optional_text],
    }
}
fn stickers<'de: 'a, 'a, D: serde::Deserializer<'de>>(
    decoder: D,
) -> Result<Vec<Sticker<'a>>, D::Error> {
    crate::session_document::bounded::<D, Sticker<'a>, { crate::workspace::MAX_UNITS }>(decoder)
}

pub(crate) struct Source<'a> {
    plan: &'a Plan,
    fields: Fields<'a>,
}
impl<'a> Source<'a> {
    pub fn read(plan: &'a Plan, saved: &'a [u8], cancel: &AtomicBool) -> Result<Self, Error> {
        check(cancel)?;
        if !plan.matches(saved) {
            return Err(Error::Revision);
        }
        let fields = crate::json_utf8::from_slice(saved).map_err(|_| Error::Session)?;
        check(cancel)?;
        Ok(Self { plan, fields })
    }
    pub fn take_stickers(&mut self) -> Vec<Sticker<'a>> {
        std::mem::take(&mut self.fields.stickers)
    }
    /// Use final references after successful resource publication; indexes never change their bound save baseline.
    pub fn index(
        self,
        assets: &[Asset<'_>],
        timestamp_ms: u64,
        cancel: &AtomicBool,
    ) -> Result<Value, Error> {
        check(cancel)?;
        if assets.len() > crate::workspace::MAX_UNITS {
            return Err(Error::Budget);
        }
        let index = self
            .fields
            .workflow_asset_archive_index
            .map(|raw| serde_json::from_str(raw.get()).map_err(|_| Error::Session))
            .transpose()?
            .unwrap_or_default();
        build_index(self.plan, index, assets, timestamp_ms, cancel)
    }
}

fn build_index(
    plan: &Plan,
    mut index: Map<String, Value>,
    assets: &[Asset<'_>],
    timestamp_ms: u64,
    cancel: &AtomicBool,
) -> Result<Value, Error> {
    let version = index
        .get("version")
        .map(Value::as_u64)
        .unwrap_or(Some(0))
        .ok_or(Error::Session)?;
    if version > u32::MAX as u64 {
        return Err(Error::Session);
    }
    otter_core::btree::put_json(&mut index, "version", version.max(1).into());
    let mut workflows = match index.remove("workflows") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(workflows)) => workflows,
        _ => return Err(Error::Session),
    };
    let mut by_id = HashMap::with_capacity(assets.len());
    for asset in assets {
        check(cancel)?;
        if crate::workspace_id::UnitId::parse(asset.sticker_id).is_none() {
            return Err(Error::Node);
        }
        if by_id.insert(asset.sticker_id, asset).is_some() {
            return Err(Error::Node);
        }
        for reference in [Some(asset.src), asset.preview_src].into_iter().flatten() {
            // Inline content must first be published by the resource owner; do not copy large images into every workflow index.
            if reference.starts_with("data:image")
                || reference.len() > 32 * 1024
                || reference.contains('\0')
            {
                return Err(Error::Content);
            }
        }
    }
    let timestamp = timestamp_ms.to_string();
    for (id, hint) in &plan.archive_hints().workflows {
        check(cancel)?;
        let mut nodes = Map::new();
        for (node, hint) in &hint.nodes {
            check(cancel)?;
            let Some(asset) = by_id.get(hint.sticker_id.as_str()) else {
                continue;
            };
            otter_core::btree::json_insert(
                &mut nodes,
                node.clone(),
                otter_core::json_obj_lit! {
                    "stickerId" => asset.sticker_id,
                    "updatedAt" => timestamp.as_str(),
                    "src" => if asset.src.is_empty() { None } else { Some(asset.src) },
                    "previewSrc" => asset.preview_src,
                },
            );
        }
        // Match mainline: replace nodes wholesale in matching workflows and preserve unmatched old workflows unchanged.
        otter_core::btree::json_insert(
            &mut workflows,
            id.clone(),
            otter_core::json_obj_lit! {
                "updatedAt" => timestamp.as_str(),
                "nodes" => Value::Object(nodes),
            },
        );
    }
    otter_core::btree::put_json(&mut index, "workflows", Value::Object(workflows));
    let value = Value::Object(index);
    // A unified encoding limit covers old indexes and new nodes; never carry arbitrarily large legacy fields into the next save.
    let result =
        crate::session_write::measure(&value, cancel, crate::session_document::MAX_SESSION_BYTES);
    check(cancel)?;
    result.map_err(|_| Error::Budget)?;
    Ok(value)
}

#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
use serde_json::json;
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-save")))]
#[path = "session_workflow_archive_tests.rs"]
mod tests;
