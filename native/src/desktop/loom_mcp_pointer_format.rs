use super::*;
pub(super) fn anchors(s: &State, [x, y, w, h]: [f32; 4]) -> String {
    if s.force_redaction() {
        return String::new();
    }
    let c = s.canvas.borrow();
    let mut out = String::new();
    for (i, a) in c.editor.elements().iter().enumerate() {
        if !c.editor.element_effective_visible(i) || crate::editor::is_privacy_redaction(a) {
            continue;
        }
        let Some(b) = crate::group_bounds::bounds(a) else {
            continue;
        };
        if b.high.x < x || b.high.y < y || b.low.x > x + w || b.low.y > y + h {
            continue;
        }
        let tag = match a.tool {
            crate::editor::Tool::Serial => format!(
                "#{}",
                a.text
                    .as_ref()
                    .and_then(|t| t.content().parse::<u32>().ok())
                    .unwrap_or(0)
            ),
            crate::editor::Tool::Text => "callout/text".into(),
            t => format!("{t:?}"),
        };
        let (mut lo, mut hi) = (b.low, b.high);
        if a.tool == crate::editor::Tool::Arrow || a.arrow {
            let pivot = crate::rotation::center(&a.points);
            if let (Some(p), Some(q)) = (a.points.first(), a.points.last()) {
                lo = crate::rotation::rotate(*p, pivot, a.rotation);
                hi = crate::rotation::rotate(*q, pivot, a.rotation);
            }
        }
        out.push_str(&format!(
            "{tag} ({:.0},{:.0})->({:.0},{:.0}); ",
            (lo.x - x).clamp(0., w),
            (lo.y - y).clamp(0., h),
            (hi.x - x).clamp(0., w),
            (hi.y - y).clamp(0., h)
        ));
        if out.len() >= 500 {
            break;
        }
    }
    clean_note(&out)
}

pub(super) fn prompt(rows: &Receipts) -> String {
    let one = rows.len() == 1;
    let mut lines = Vec::new();
    if one {
        let (id, [w, h]) = &rows[0];
        lines.push(format!(
            "[{} · {w}×{h}]\n{}: {id}",
            tr("pointer-title"),
            tr("pointer-handle")
        ));
    } else {
        lines.push(format!(
            "[{} · {}]",
            tr("pointer-title"),
            crate::ui_text::format("pointer-total", &[("count", (rows.len() as u32).into())])
        ));
        for (i, (id, [w, h])) in rows.iter().enumerate() {
            lines.push(format!("{}. {id} ({w}×{h})", i + 1))
        }
    }
    let id = if one {
        rows[0].0.as_str()
    } else {
        "@otter:ctx_..."
    };
    let json = format!(r#"{{"handle": "{id}"}}"#);
    lines.push(crate::ui_text::format(
        if one {
            "pointer-single"
        } else {
            "pointer-many"
        },
        &[("json", json.into())],
    ));
    format!("{}\n\n", lines.join("\n"))
}
