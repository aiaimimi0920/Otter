//! Appearance model and read-only restoration boundary; no real profile access or node execution.
use super::*;
fn id(name: &str) -> UnitId {
    UnitId::parse(name).unwrap()
}
#[test]
fn visibility_roundtrip_chinese_reset_and_clone_are_independent() {
    let empty = Visibility::default();
    let hidden = empty.edited("中文🙂", Some(false)).unwrap();
    let shown = hidden.edited("中文🙂", Some(true)).unwrap();
    assert!(Arc::ptr_eq(
        &empty.0,
        &empty.edited("unset", None).unwrap().0
    ));
    assert!(Arc::ptr_eq(
        &hidden.0,
        &hidden.edited("中文🙂", Some(false)).unwrap().0,
    ));
    assert_eq!(empty.get("中文🙂"), None);
    assert_eq!(hidden.get("中文🙂"), Some(false));
    let wire = serde_json::to_string(&shown).unwrap();
    assert_eq!(wire, r#"{"中文🙂":true}"#);
    assert_eq!(Visibility::read(&wire).unwrap(), shown);
    assert!(shown.edited("中文🙂", None).unwrap().is_empty());
}
#[test]
fn malformed_duplicate_nonboolean_null_and_invalid_names_are_rejected() {
    for raw in [
        "null",
        "[]",
        "true",
        r#"{"a":null}"#,
        r#"{"a":0}"#,
        r#"{"a":true,"a":false}"#,
        r#"{"":true}"#,
        r#"{"a\n":true}"#,
    ] {
        assert!(Visibility::read(raw).is_err(), "{raw}");
    }
    for name in ["".into(), "x".repeat(257), "a\0b".into()] {
        assert_eq!(
            Visibility::default().edited(&name, Some(true)),
            Err(Error::InvalidPort)
        );
    }
}
#[test]
fn count_and_byte_budgets_reject_without_changing_the_candidate() {
    let raw = serde_json::to_string(
        &(0..MAX_PORTS)
            .map(|i| (format!("p{i}"), true))
            .collect::<BTreeMap<_, _>>(),
    )
    .unwrap();
    let value = Visibility::read(&raw).unwrap();
    assert_eq!(value.edited("extra", Some(true)), Err(Error::Capacity));
    assert_eq!(value.get("extra"), None);

    let padded = format!(r#"{{"kept":true}}{}"#, " ".repeat(MAX_BYTES - 13));
    assert_eq!(padded.len(), MAX_BYTES);
    assert_eq!(Visibility::read(&padded).unwrap().get("kept"), Some(true));
    assert_eq!(Visibility::read(&(padded + " ")), Err(Error::Capacity));

    let mut dense: BTreeMap<_, _> = (0..124)
        .map(|i| (format!("{i:03}{}", "x".repeat(253)), true))
        .collect();
    let raw = serde_json::to_string(&dense).unwrap();
    let last = "z".repeat(MAX_BYTES - raw.len() - 8);
    dense.insert(last.clone(), true);
    let raw = serde_json::to_string(&dense).unwrap();
    assert_eq!(raw.len(), MAX_BYTES);
    let value = serde_json::from_str::<Visibility>(&raw).unwrap();
    assert_eq!(value.get(&last), Some(true));
    assert_eq!(value.edited(&last, Some(false)), Err(Error::Capacity));
    assert_eq!(value.get(&last), Some(true));
    dense.insert(last, false);
    let raw = serde_json::to_string(&dense).unwrap();
    assert_eq!(raw.len(), MAX_BYTES + 1);
    assert!(serde_json::from_str::<Visibility>(&raw)
        .unwrap_err()
        .to_string()
        .starts_with("port visibility byte limit exceeded"));
}
#[test]
fn appearance_changes_do_not_retire_execution_identity_or_topology_or_links() {
    let unit = id("unit");
    let mut workspace = Workspace::with_initial(unit.clone());
    workspace.add_units([id("target")]).unwrap();
    workspace
        .add_link(crate::workspace::Link {
            id: id("link"),
            from_unit: unit.clone(),
            from_port: "same".into(),
            to_unit: id("target"),
            to_port: "same".into(),
        })
        .unwrap();
    let links = workspace.links().to_vec();
    let identity = workspace.identity_stamp();
    let topology = workspace.topology_stamp();
    let appearance = workspace.appearance_stamp();
    assert!(!workspace
        .set_port_visibility(&unit, Visibility::default())
        .unwrap());
    assert!(appearance.matches(&workspace));
    let candidate = workspace.clone();
    workspace
        .set_port_visibility(
            &unit,
            Visibility::default().edited("same", Some(false)).unwrap(),
        )
        .unwrap();
    assert!(!appearance.matches(&workspace));
    assert!(appearance.matches(&candidate));
    let retained = workspace.appearance_stamp();
    workspace.retain_units(|_| true);
    assert!(retained.matches(&workspace));
    assert_eq!(workspace.port_visibility(&unit).get("same"), Some(false));
    assert!(identity.matches(&workspace) && topology.matches(&workspace));
    assert_eq!(workspace.links(), links);
    let appearance = workspace.appearance_stamp();
    assert!(!workspace
        .set_port_visibility(&unit, workspace.port_visibility(&unit))
        .unwrap());
    assert!(appearance.matches(&workspace));
}
#[test]
fn deleted_units_and_clear_release_overrides_and_missing_unit_cannot_edit() {
    let unit = id("unit");
    let mut workspace = Workspace::with_initial(unit.clone());
    let value = Visibility::default().edited("output", Some(false)).unwrap();
    assert_eq!(
        workspace.set_port_visibility(&id("missing"), value.clone()),
        Err(Error::MissingUnit)
    );
    workspace.set_port_visibility(&unit, value.clone()).unwrap();
    workspace.retain_units(|_| false);
    assert!(workspace.visibility_records().is_empty());
    workspace.add_units([unit.clone()]).unwrap();
    assert!(workspace.port_visibility(&unit).is_empty());
    workspace.set_port_visibility(&unit, value).unwrap();
    workspace.clear();
    assert!(workspace.visibility_records().is_empty());
}
