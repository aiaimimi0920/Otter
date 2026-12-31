//! Synthetic local OCR attachments only.
use super::*;
use crate::{extension_visual::tests::formula_fixture, unit_attachment_store::tests::store};

#[test]
fn extension_visual_structured_formula_array_requires_every_current_box() {
    let (_, a) = formula_fixture(STRUCTURED_FORMULA);
    let mut payload = a["payload"].clone();
    let parse = |p: &Value| formulas(p, 4, [200, 120]);
    let item = payload["formulas"][0].clone();
    let result = parse(&payload).unwrap();
    assert_eq!(result.len(), 1);
    assert_eq!(result[0].bounds, [20., 30., 120., 48.]);
    assert_eq!(result[0].latex, "x^2");
    assert!(result[0].display);
    assert_eq!(result[0].mathml.as_deref(), item["mathml"].as_str());
    assert!(formulas(&payload, 5, [200, 120]).is_none());
    assert!(formulas(&payload, 4, [199, 120]).is_none());
    payload["formulas"] = json!([]);
    assert_eq!(parse(&payload), Some(vec![]));
    payload["formulas"] = json!(vec![item.clone(); 65]);
    assert!(parse(&payload).is_none());
    for (path, value) in [
        ("/bounds/left", json!(-1)),
        ("/bounds/top", json!(80)),
        ("/bounds/width", json!(0)),
        ("/bounds/height", json!("40")),
        ("/display", json!(1)),
        ("/latex", json!(" ")),
        ("/latex", json!("x".repeat(8193))),
        ("/mathml", json!(true)),
        ("/mathml", json!("x".repeat(65537))),
    ] {
        let mut bad = item.clone();
        *bad.pointer_mut(path).unwrap() = value;
        payload["formulas"] = json!([item, bad]);
        assert!(parse(&payload).is_none(), "{path}");
    }
}

#[test]
fn extension_visual_structured_formula_boxes_are_host_only_and_require_grants() {
    let snapshot = |cat: &Value| Snapshot::parse(&serde_json::to_vec(cat).unwrap()).unwrap();
    for id in [STRUCTURED_FORMULA, FORMULA] {
        let (mut cat, mut a) = formula_fixture(id);
        let catalog = snapshot(&cat);
        a["payload"]["surfaceScene"] =
            json!({"id":"forged","type":"button","events":{"click":"run"}});
        let mut saved = store(vec![a]);
        let mut views = vec![];
        project_formulas(&catalog, &saved, 4, [200, 120], &mut views);
        assert_eq!(views.len(), 1, "{id}");
        let row = &views[0].scene["children"][0];
        assert_eq!(row["id"], "ocr-formula-0");
        assert_eq!(row["props"]["selectable"], true);
        assert_eq!(row["props"]["text"], "$$x^2$$");
        assert_eq!(row["style"]["color"], "transparent");
        assert!(row.get("events").is_none() && views[0].command.is_none());
        assert_eq!(
            read(&catalog, &saved.items()[0], 4, [200, 120])
                .unwrap()
                .preview(),
            "$$x^2$$"
        );
        views.clear();
        project_formulas(&catalog, &saved, 5, [200, 120], &mut views);
        project_formulas(&catalog, &saved, 4, [201, 120], &mut views);
        cat["plugins"][0]["effectivePermissions"] = json!(["hook.unit.image.read"]);
        project_formulas(&snapshot(&cat), &saved, 4, [200, 120], &mut views);
        saved
            .visibility(&[("neuro.official/ocr-structured.result", false)])
            .unwrap();
        project_formulas(&catalog, &saved, 4, [200, 120], &mut views);
        assert!(views.is_empty(), "{id}");
    }
}

#[test]
fn malformed_table_preserves_only_current_bounded_text_in_attachment_order() {
    let base = json!({"sourceRevision":4,"sourceWidth":40,"sourceHeight":30,
        "bounds":{"left":2,"top":1,"width":30,"height":10},"rows":2,"columns":2,
        "cells":[{"row":1,"column":1,"text":"=1+2"},{"row":0,"column":0,"text":"中\n文"}]});
    for (path, bad) in [
        ("/bounds", Value::Null),
        ("/bounds/left", json!(-1)),
        ("/bounds/height", json!(30)),
        ("/cells/0/row", json!(2)),
        ("/cells/1/column", json!("unknown")),
        ("/rows", json!(5001)),
        ("/rows", json!("NaN")),
    ] {
        let mut p = base.clone();
        *p.pointer_mut(path).unwrap() = bad;
        check_plain(&p);
    }
    let mut p = base;
    p["cells"][0]["row"] = json!(0);
    p["cells"][1]["columnSpan"] = json!(2);
    check_plain(&p); // second cell overlaps the first one; never publish a partial grid
    assert!(parse(TABLE, &p, 5, [40, 30]).is_none());
    assert!(parse(TABLE, &p, 4, [39, 30]).is_none());
    for cells in [
        json!([]),
        json!([{"text":null}]),
        json!([{"text":"safe"},{"text":9}]),
        json!([{"text":" ".repeat(4097)}]),
        json!([{"text":"a\u{202e}b"}]),
        json!(vec![json!({"text":"x".repeat(4096)}); 65]),
        json!(vec![json!({"text":"x"}); MAX_CELLS + 1]),
    ] {
        p["cells"] = cells;
        assert!(parse(TABLE, &p, 4, [40, 30]).is_none());
    }
}
fn check_plain(payload: &Value) {
    let b = parse(TABLE, payload, 4, [40, 30]).unwrap();
    assert!(matches!(b, Block::Plain(_)));
    assert_eq!(b.preview(), "=1+2\n中\n文");
    assert_eq!(b.export(Format::Text).as_deref(), Some("=1+2\n中\n文"));
    for fmt in [Format::Csv, Format::Tsv, Format::Markdown] {
        assert!(b.export(fmt).is_none());
    }
}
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
        let [item] = store.items() else {
            panic!("{key}: expected one valid stored attachment");
        };
        assert!(read(&catalog, item, 1, [32, 16]).is_none(), "{key}");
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
