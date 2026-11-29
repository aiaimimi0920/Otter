//! Local-only structured OCR v1. Reserved attachments never supply a scene or command.
use super::{Snapshot, Stored, OCR};
use otter_core::structured_ocr_export::{latex, Format, Grid, MAX_CELLS};
use serde_json::Value;

pub const TABLE: &str = "neuro.official/ocr.tables.v1";
pub const FORMULA: &str = "neuro.official/ocr.formulas.v1";
pub fn reserved(id: &str) -> bool {
    matches!(id, TABLE | FORMULA)
}
pub enum Block {
    Table(Grid),
    Formula(String),
}
impl Block {
    pub fn preview(&self) -> String {
        match self {
            Self::Formula(text) => text.clone(),
            Self::Table(g) => {
                let (rows, cols) = g.size();
                let mut lines = Vec::new();
                for r in 0..rows.min(8) {
                    let mut cells = Vec::new();
                    for c in 0..cols.min(8) {
                        let mut chars = g.at(r, c).unwrap().chars();
                        let mut s: String = chars
                            .by_ref()
                            .take(48)
                            .map(|v| if v.is_control() { ' ' } else { v })
                            .collect();
                        if chars.next().is_some() {
                            s.push('…');
                        }
                        cells.push(s);
                    }
                    if cols > 8 {
                        cells.push("…".into());
                    }
                    lines.push(cells.join(" │ "));
                }
                if rows > 8 {
                    lines.push("…".into());
                }
                lines.join("\r\n")
            }
        }
    }
    pub fn export(&self, format: Format) -> Option<String> {
        match self {
            Self::Table(g) => {
                let (r, c) = g.size();
                g.render(format, [0, 0, r, c])
            }
            Self::Formula(s) if format == Format::Text => Some(s.clone()),
            _ => None,
        }
    }
}
/// One block per attachment, not one implicit table inferred from OCR text.
pub fn read(catalog: &Snapshot, item: &Stored, revision: u64, size: [u32; 2]) -> Option<Block> {
    let a = &item.attachment;
    if !item.is_visible()
        || a.plugin() != OCR
        || a.schema() != "1"
        || !reserved(a.type_id())
        || !catalog
            .visual_declarations("dataTypes")
            .any(|d| d.plugin == OCR && d.id == a.type_id())
    {
        return None;
    }
    parse(a.type_id(), a.payload()?, revision, size)
}
fn nat(v: &Value) -> Option<usize> {
    usize::try_from(v.as_u64()?).ok()
}
fn parse(id: &str, p: &Value, revision: u64, size: [u32; 2]) -> Option<Block> {
    if p.get("sourceRevision")?.as_u64()? != revision
        || size.contains(&0)
        || p.get("sourceWidth")?.as_u64()? != u64::from(size[0])
        || p.get("sourceHeight")?.as_u64()? != u64::from(size[1])
    {
        return None;
    }
    let b = p.get("bounds")?;
    for (offset, len, max) in [("left", "width", size[0]), ("top", "height", size[1])] {
        let (n, length) = (b.get(offset)?.as_f64()?, b.get(len)?.as_f64()?);
        if !n.is_finite()
            || !length.is_finite()
            || n < 0.
            || length <= 0.
            || n + length > f64::from(max)
        {
            return None;
        }
    }
    match id {
        FORMULA => Some(Block::Formula(latex(
            p.get("latex")?.as_str()?,
            p.get("display")?.as_bool()?,
        )?)),
        TABLE => {
            let mut grid = Grid::new(nat(p.get("rows")?)?, nat(p.get("columns")?)?)?;
            let cells = p.get("cells")?.as_array()?;
            if cells.len() > MAX_CELLS {
                return None;
            }
            for cell in cells {
                let span = |k| cell.get(k).map_or(Some(1), nat);
                let text = match cell.get("text")? {
                    Value::Null => "",
                    v => v.as_str()?,
                };
                grid.place(
                    nat(cell.get("row")?)?,
                    nat(cell.get("column")?)?,
                    span("rowSpan")?,
                    span("columnSpan")?,
                    text,
                )?;
            }
            Some(Block::Table(grid))
        }
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn only_visible_official_declared_current_attachment_reaches_local_reader() {
        use crate::{extension_visual::tests::catalog_value, unit_attachment_store::tests as f};
        let mut cat = catalog_value();
        cat["contributions"]["dataTypes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":FORMULA,"pluginId":OCR,"scopeId":"scope:ocr"}));
        let catalog = Snapshot::parse(&serde_json::to_vec(&cat).unwrap()).unwrap();
        let mut a = f::attachment();
        a["typeId"] = FORMULA.into();
        a["attachmentId"] = "neuro.official/ocr.formula-1".into();
        a["payload"] = json!({"sourceRevision":1,"sourceWidth":32,"sourceHeight":16,"bounds":{"left":0,"top":0,"width":32,"height":16},"latex":"a/b","display":false,
            "surfaceScene":{"id":"ignored","type":"button","props":{"text":"opaque"}}});
        let store = f::store(vec![a.clone()]);
        let item = &store.items()[0];
        assert_eq!(
            read(&catalog, item, 1, [32, 16]).unwrap().preview(),
            "$a/b$"
        );
        assert!(read(
            &crate::extension_visual::tests::catalog(),
            item,
            1,
            [32, 16]
        )
        .is_none());
        assert!(read(&catalog, item, 2, [32, 16]).is_none());
        for (key, value) in [
            ("overlayVisible", json!(false)),
            ("schemaVersion", json!("2")),
            ("pluginId", json!("neuro.official/other")),
        ] {
            let mut bad = a.clone();
            bad[key] = value;
            if key == "pluginId" {
                bad["attachmentId"] = "neuro.official/other.formula-1".into();
            }
            let store = f::store(vec![bad]);
            assert!(
                !store
                    .items()
                    .iter()
                    .any(|item| read(&catalog, item, 1, [32, 16]).is_some()),
                "{key}"
            );
        }
    }
    #[test]
    fn geometry_and_payload_are_bounded_before_projection() {
        let base = json!({"sourceRevision":4,"sourceWidth":40,"sourceHeight":30,"bounds":{"left":2,"top":1,"width":30,"height":10},"rows":2,"columns":2,"cells":[{"row":1,"column":1,"text":"乙"},{"row":0,"column":0,"text":null}]});
        let parse_table = |v: &Value| parse(TABLE, v, 4, [40, 30]);
        assert_eq!(
            parse_table(&base).unwrap().export(Format::Text).unwrap(),
            "\t\n\t乙"
        );
        for (path, value) in [
            ("/sourceRevision", json!(5)),
            ("/sourceWidth", json!(41)),
            ("/bounds/left", json!(-1)),
            ("/bounds/height", json!(30)),
            ("/rows", json!(5001)),
            ("/cells/0/row", json!(2)),
            ("/cells/0/text", json!("x".repeat(4097))),
            ("/cells/0/text", json!(42)),
        ] {
            let mut v = base.clone();
            *v.pointer_mut(path).unwrap() = value;
            assert!(parse_table(&v).is_none(), "{path}");
        }
        let mut f = base;
        f["latex"] = json!("x+1");
        f["display"] = json!(true);
        assert_eq!(
            parse(FORMULA, &f, 4, [40, 30]).unwrap().preview(),
            "$$x+1$$"
        );
        f["latex"] = Value::Null;
        assert!(parse(FORMULA, &f, 4, [40, 30]).is_none());
    }
}
