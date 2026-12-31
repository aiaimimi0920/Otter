use super::*;
use crate::surface_text::Engine;

#[test]
fn font_family_parser_has_bounded_names_quotes_and_generic_identity() {
    let parsed = parse(" 'Segoe UI' , Microsoft   YaHei, MONOSPACE, 'serif', 微软雅黑 ").unwrap();
    assert_eq!(
        parsed.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(),
        [
            "Segoe UI",
            "Microsoft YaHei",
            "monospace",
            "serif",
            "微软雅黑"
        ]
    );
    assert!(parsed[2].generic && !parsed[3].generic);
    for bad in [
        "", " ", ",serif", "serif,", "'serif", "'a'junk", "inherit", "DEFAULT", "12px", "a -b",
        "url(x)", "a;b", "a\\b", "'a,b'", "a\0b", "🙂",
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
    assert!(parse(&"a".repeat(32)).is_err());
    assert!(parse(&["a"; 9].join(",")).is_err());
    assert!(parse(&vec!["一".repeat(31); 3].join(",")).is_err());
    let mut boundary = vec![format!("\"{}\"", "a".repeat(29)); 8];
    boundary[0] = format!("\"{}\"", "a".repeat(30));
    let boundary = boundary.join(",");
    assert_eq!(boundary.len(), 256);
    assert!(parse(&boundary).is_ok());
    assert!(parse(&(boundary + " ")).is_err());
}

#[test]
fn font_family_native_selection_is_ordered_lazy_cached_and_bounded() {
    let engine = Engine::new().unwrap();
    assert!(engine.families.borrow().collection.is_none());
    assert!(engine.resolve_family("url(secret)").is_err());
    assert!(engine.families.borrow().collection.is_none());
    let first = engine
        .resolve_family("MissingOtterFamily, Consolas, Segoe UI")
        .unwrap();
    assert_eq!(&*first, "Consolas");
    assert!(Rc::ptr_eq(
        &first,
        &engine
            .resolve_family("MissingOtterFamily, Consolas, Segoe UI")
            .unwrap()
    ));
    assert_eq!(
        &*engine.resolve_family("Segoe UI, Consolas").unwrap(),
        "Segoe UI"
    );
    assert_eq!(&*engine.resolve_family("monospace").unwrap(), "Consolas");
    assert_eq!(&*engine.resolve_family("serif").unwrap(), "Times New Roman");
    assert_eq!(&*engine.resolve_family("'monospace'").unwrap(), "Segoe UI");
    assert_eq!(&*engine.resolve_family("OtterMissing").unwrap(), "Segoe UI");
    for i in 0..140 {
        let value = engine
            .resolve_family(&format!("OtterMissing{i}, sans-serif"))
            .unwrap();
        assert_eq!(&*value, "Segoe UI");
        assert!(engine.families.borrow().selected.len() <= 64);
    }
    assert_eq!(&*first, "Consolas"); // Clearing caches does not dangle Rc references retained by old scenes.
}
