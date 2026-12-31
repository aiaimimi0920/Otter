//! Only the host builds selectable formula boxes. A formula attachment is data,
//! never an executable Surface scene, and a cropped result is not a whole pin.
use super::{formulas, Formula, Snapshot, OCR_STRUCTURED};
use crate::{
    extension_visual::{scene, Bounds, Visual, OCR, TRANSLATE},
    extension_when::{Context, UnitKind},
    unit_attachment_store::Store,
};
use otter_core::json_obj_lit;
use serde_json::Value;

pub fn project_formulas(
    catalog: &Snapshot,
    store: &Store,
    revision: u64,
    size: [u32; 2],
    visuals: &mut Vec<Visual>,
) {
    if visuals
        .iter()
        .any(|v| v.plugin == TRANSLATE && !v.placeholder)
        || !store
            .items()
            .iter()
            .any(|i| i.attachment.plugin() == OCR_STRUCTURED)
    {
        return;
    }
    let types: Vec<_> = store
        .items()
        .iter()
        .map(|i| i.attachment.type_id())
        .collect();
    let context = Context {
        kind: Some(UnitKind::Sticker),
        has_image: true,
        attachment_types: &types,
    };
    let Some(command) = catalog
        .command(super::FORMULA_COMMAND, &context)
        .filter(|c| {
            c.plugin() == OCR_STRUCTURED
                && c.permits("hook.unit.image.read")
                && c.permits("hook.unit.attachments.write")
        })
    else {
        return;
    };
    let Some((item, mut results)) = store.items().iter().find_map(|item| {
        let a = &item.attachment;
        if a.plugin() != OCR_STRUCTURED
            || !super::declared(catalog, item)
            || !catalog.declares(command.scope(), "dataTypes", a.type_id())
        {
            return None;
        }
        let data = formulas(a.payload()?, revision, size)?;
        (!data.is_empty()).then_some((a, data))
    }) else {
        return;
    };
    results.sort_by(|a, b| {
        a.bounds[1]
            .total_cmp(&b.bounds[1])
            .then(a.bounds[0].total_cmp(&b.bounds[0]))
    });
    // Keep independent formula boxes in the same text frame as ordinary OCR
    // when possible. A drag across rows can then include a formula between them.
    if let Some(ocr) = visuals.iter_mut().find(|v| {
        v.plugin == OCR
            && v.local_copy
            && v.scene["id"] == "ocr-overlay-root"
            && matches!(
                v.attachment.as_str(),
                "otter.local/ocr.result" | "neuro.official/ocr.result"
            )
    }) {
        if insert_rows(&mut ocr.scene, &results, size) {
            return;
        }
    }
    if visuals.len() >= 32 {
        return;
    }
    let children: Vec<_> = results
        .iter()
        .enumerate()
        .map(|(i, f)| row(i, f, size))
        .collect();
    let root = json_obj_lit! {
        "id" => "ocr-formula-root", "type" => "stack",
        "layout" => json_obj_lit! { "position" => "relative", "width" => "100%", "height" => "100%" },
        "children" => children,
    };
    if let Some(scene) = scene::sanitize(&root, None, true, Some(true)) {
        visuals.push(Visual {
            plugin: OCR_STRUCTURED.into(),
            attachment: item.id().into(),
            descriptor: "otter.local/ocr-formulas".into(),
            bounds: Bounds::UnitInset(0.),
            scene,
            command: None,
            local_copy: true,
            generation: catalog.generation(),
            revision: item.revision(),
            placeholder: false,
            unavailable: None,
        });
    }
}

fn row(index: usize, formula: &Formula, size: [u32; 2]) -> Value {
    let percent = |n: usize| format!("{:.5}%", 100. * formula.bounds[n] / size[n % 2] as f32);
    let marker = if formula.display { "$$" } else { "$" };
    json_obj_lit! {
        "id" => format!("ocr-formula-{index}"), "type" => "text",
        "props" => json_obj_lit! {
            "text" => format!("{marker}{}{marker}", formula.latex), "selectable" => true,
        },
        "layout" => json_obj_lit! {
            "position" => "absolute", "left" => percent(0), "top" => percent(1),
            "width" => percent(2), "height" => percent(3),
            "overflowX" => "hidden", "overflowY" => "hidden",
        },
        "style" => json_obj_lit! {
            "color" => "transparent", "background" => "transparent", "whiteSpace" => "pre",
        },
    }
}

fn insert_rows(scene: &mut Value, formulas: &[Formula], size: [u32; 2]) -> bool {
    let Some(rows) = scene["children"].as_array_mut() else {
        return false;
    };
    let box_of = |node: &Value| {
        if !node["id"].as_str()?.starts_with("ocr-block-") {
            return None;
        }
        let mut b = [0.; 4];
        for (i, key) in ["left", "top", "width", "height"].into_iter().enumerate() {
            let pct = node["layout"][key]
                .as_str()?
                .strip_suffix('%')?
                .parse::<f32>()
                .ok()?;
            if !(0.0..=100.).contains(&pct) {
                return None;
            }
            b[i] = pct * size[i % 2] as f32 / 100.;
        }
        Some(b)
    };
    let Some(boxes) = rows.iter().map(box_of).collect::<Option<Vec<_>>>() else {
        return false;
    };
    // Never put a second selectable run on top of actual text in a mixed
    // line. Its OCR clusters already provide the replacement coordinates.
    let mut additions = Vec::new();
    for (i, f) in formulas.iter().enumerate() {
        let [x, y, w, h] = f.bounds;
        if boxes.iter().any(|[l, t, width, height]| {
            (x + w).min(l + width) - x.max(*l) > w * 0.5
                && (y + h).min(t + height) - y.max(*t) > h * 0.5
        }) {
            continue;
        }
        let pos = boxes
            .iter()
            .position(|b| b[1] + b[3] * 0.5 > y + h * 0.5)
            .unwrap_or(rows.len());
        additions.push((pos, row(i, f, size)));
    }
    for (pos, node) in additions.into_iter().rev() {
        rows.insert(pos, node);
    }
    true
}
