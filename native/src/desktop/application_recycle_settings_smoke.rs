//! Real HWND verification of menu requests, modal transactions, pruning, and settings save/autosave; fixtures inject dialog selections.
use super::*;

// Inject the dialog result, not a second implementation of the transaction.
pub(in crate::desktop::application) unsafe fn verify_shared_preferences(
    app: &mut Application,
) -> Result<()> {
    use crate::desktop::{cache_input, context_menu, group_lock, naming_input};
    let naming = naming_input::COMMAND;
    let cache = cache_input::COMMAND;
    assert!(group_lock::allows(naming) && group_lock::allows(cache));

    let hwnd = app.documents[0].window.0;
    let open =
        |app: &Application, command| context_menu::execute(hwnd, &app.documents[0].state, command);
    let snapshot = |app: &Application| app.snapshot_preferences_draft().unwrap();
    let before = snapshot(app);
    let source = app.naming_document.clone();
    let unchanged = |app: &Application| {
        assert!(snapshot(app) == before);
        assert!(std::sync::Arc::ptr_eq(&source, &app.naming_document));
        assert!(!app.modals.blocked());
        assert!(app.frozen_library.borrow().configure_recycle.is_none());
    };

    for (command, expected) in [(naming, Page::Naming), (cache, Page::Cache)] {
        open(app, command)?;
        app.edit_preferences_with(|app, owner, page, _, draft| {
            assert_eq!(owner, hwnd);
            assert!(page == expected && draft == before && app.modals.blocked());
            // A second document must not queue another dialog while this one owns the modal.
            let other = &app.documents[1];
            context_menu::execute(other.window.0, &other.state, cache).unwrap();
            None
        })?;
        unchanged(app);
    }

    let mut valid = before.clone();
    valid.naming.sticker_save_pattern = "共享_{shortId}_{width}x{height}".into();
    valid.naming.drag_export_pattern = "拖出_{title}".into();
    valid.naming.clipboard_file_pattern = "剪贴板_{kind}".into();
    valid.naming.title_max_length = 12;
    valid.cache.temp_cache_max_bytes = 64 * 1024 * 1024;
    valid.cache.temp_cache_retention_days = 4;
    let mut bad_naming = valid.clone();
    bad_naming.naming.sticker_save_pattern = "{bad}".into();
    let mut bad_cache = valid.clone();
    bad_cache.cache.temp_cache_max_bytes = 1;
    for (label, draft) in [("naming", bad_naming), ("cache", bad_cache)] {
        open(app, naming)?;
        let error = app
            .edit_preferences_with(|_, _, _, _, _| Some(draft))
            .expect_err(label);
        assert_eq!(error.code(), E_INVALIDARG, "{label}");
        unchanged(app);
    }

    // Test both stale-value guards independently with an edit made by another document.
    for (command, expected) in [(naming, Page::Naming), (cache, Page::Cache)] {
        let mut concurrent = before.clone();
        if expected == Page::Naming {
            concurrent.naming.title_max_length = if before.naming.title_max_length == 17 {
                18
            } else {
                17
            };
        } else {
            concurrent.cache.temp_cache_retention_days =
                if before.cache.temp_cache_retention_days == 0 {
                    1
                } else {
                    0
                };
        }
        open(app, command)?;
        let error = app
            .edit_preferences_with(|app, _, page, _, _| {
                assert!(page == expected);
                let other = &app.documents[1].state;
                if page == Page::Naming {
                    *other.naming.borrow_mut() = concurrent.naming.clone();
                } else {
                    other.cache_policy.set(concurrent.cache);
                }
                Some(valid.clone())
            })
            .expect_err("stale preferences draft");
        assert_eq!(error.code(), E_ABORT);
        assert!(snapshot(app) == concurrent);
        *app.naming.borrow_mut() = before.naming.clone();
        app.cache_policy.set(before.cache);
        unchanged(app);
    }

    open(app, cache)?;
    app.edit_preferences_with(|_, _, page, _, _| {
        assert!(page == Page::Cache);
        Some(valid.clone())
    })?;
    assert!(snapshot(app) == valid);
    for doc in &app.documents[..2] {
        assert!(*doc.state.naming.borrow() == valid.naming);
        assert_eq!(doc.state.cache_policy.get(), valid.cache);
    }
    *app.naming.borrow_mut() = before.naming.clone();
    app.cache_policy.set(before.cache);
    unchanged(app);
    println!("native-naming-input-smoke: cancel=true invalid-preserved=true shared=true dialogs=false cache=true page-routing=true stale=true modal-blocked=true");
    Ok(())
}

fn policy(count: usize) -> Policy {
    Policy {
        recycle_bin_max_entries: count,
        recycle_bin_retention_days: 0,
    }
}
unsafe fn queue(app: &Application) -> Result<()> {
    let doc = &app.documents[0];
    crate::desktop::context_menu::execute(
        doc.window.0,
        &doc.state,
        crate::desktop::reference_ui::CONFIGURE,
    )
}
unsafe fn edit(app: &mut Application, count: usize) -> Result<()> {
    app.sync_frozen_menu();
    queue(app)?;
    app.edit_recycle_settings_with(|app, _, _| {
        assert!(app.modals.blocked());
        Some(policy(count))
    })
}
unsafe fn settle(app: &mut Application, automatic: bool) -> Result<()> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        app.pending_windows(false)?;
        if automatic {
            app.pending_naming_save_auto_with(|_, _| panic!("Unexpected settings dialog"))?;
        } else {
            app.pending_naming_save_with(|_, _| panic!("Unexpected settings dialog"))?;
        }
        if app.save_job.is_none()
            && app.naming_save_job.is_none()
            && !app.recycle_maintenance_pending
        {
            return Ok(());
        }
        if std::time::Instant::now() >= deadline {
            return Err(Error::new(E_FAIL, "Recycle settings smoke timeout"));
        }
        crate::desktop::smoke_timing::sleep(std::time::Duration::from_millis(1));
    }
}
pub(in crate::desktop::application) unsafe fn run(instance: HINSTANCE) -> Result<()> {
    let first = DocumentWindow::create(instance, State::new(None, false)?, false)?;
    let mut app = Application::new(instance, first);
    app.naming_document = std::sync::Arc::new(
        crate::app_settings_document::Document::decode(br#"{"cache":{"future":{"keep":true}}}"#)
            .unwrap(),
    );
    let source = app.naming_document.clone();
    queue(&app)?;
    queue(&app)?;
    app.edit_recycle_settings_with(|app, _, _| {
        assert!(app.modals.blocked());
        None
    })?;
    if app.frozen_library.borrow().configure_recycle.is_some()
        || app.recycle_policy != Policy::default()
    {
        return Err(Error::new(
            E_FAIL,
            "Recycle settings cancellation changed state",
        ));
    }
    if edit(&mut app, 501).is_ok()
        || app.recycle_policy != Policy::default()
        || !std::sync::Arc::ptr_eq(&source, &app.naming_document)
    {
        return Err(Error::new(
            E_FAIL,
            "Invalid recycle settings changed document baseline",
        ));
    }
    let entries: Vec<_> = (0..3)
        .map(|i| {
            serde_json::json!({"entryId":format!("e-{i}"),"sourceStickerId":"a",
        "createdAt":"legacy","snapshot":{"id":"a","x":0,"y":0,"w":32,"h":32}})
        })
        .collect();
    app.restored_session.as_mut().unwrap().original =
        serde_json::to_vec(&serde_json::json!({"stickers":[],"links":[],"recycleBin":entries}))
            .unwrap()
            .into();
    edit(&mut app, 1)?;
    settle(&mut app, false)?;
    if crate::session_library::decode(
        &app.restored_session.as_ref().unwrap().original,
        crate::session_library::Kind::RecycleBin,
    )
    .unwrap()
    .entries()
    .len()
        != 1
    {
        return Err(Error::new(
            E_FAIL,
            "Recycle settings did not trigger maintenance",
        ));
    }
    let fixture = smoke_session_fixture::Directory::new()?;
    let path = fixture.target();
    let doc = &app.documents[0];
    crate::desktop::context_menu::execute(doc.window.0, &doc.state, SAVE_NAMING)?;
    app.pending_naming_save_with(|_, _| Ok(Some(path.clone())))?;
    settle(&mut app, false)?;
    let bytes = std::fs::read(&path).map_err(|error| Error::new(E_FAIL, error.to_string()))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    if value["cache"]["recycleBinMaxEntries"] != 1 || value["cache"]["future"]["keep"] != true {
        return Err(Error::new(E_FAIL, "Recycle policy save lost fields"));
    }
    edit(&mut app, 2)?;
    app.naming_autosave.set(true);
    if !app.naming_autosave_blocks_exit() {
        return Err(Error::new(
            E_FAIL,
            "Recycle-only edit did not enter autosave",
        ));
    }
    settle(&mut app, true)?;
    if app.naming_autosave_blocks_exit()
        || app.naming_document.recycle_policy().unwrap() != policy(2)
    {
        return Err(Error::new(
            E_FAIL,
            "Recycle autosave did not update baseline",
        ));
    }
    app.naming_autosave.set(false);
    let baseline = std::fs::read(&path).unwrap();
    let doc = &app.documents[0];
    crate::desktop::context_menu::execute(doc.window.0, &doc.state, UPDATE_NAMING)?;
    app.pending_naming_save_with(|_, _| panic!("Unexpected save chooser"))?;
    // Reject a competing profile write, but keep the draft-only edit below admissible.
    assert!(app.naming_save_job.is_some());
    let previous = app.runtime_prefs.borrow().clone();
    queue(&app)?;
    let conflict = app.edit_preferences_with(|_, _, _, _, mut draft| {
        draft.runtime_prefs.auto_update = !draft.runtime_prefs.auto_update;
        Some(draft)
    });
    assert_eq!(conflict.unwrap_err().code(), E_ABORT);
    assert!(*app.runtime_prefs.borrow() == previous && app.naming_save_job.is_some());
    edit(&mut app, 3)?;
    if settle(&mut app, false).is_ok() || std::fs::read(&path).unwrap() != baseline {
        return Err(Error::new(
            E_FAIL,
            "Stale settings worker overwrote recycle edit",
        ));
    }
    // Reap the pruning task first, then verify that source-window closure during modal scope installs no new preferences.
    settle(&mut app, false)?;
    queue(&app)?;
    let result = app.edit_recycle_settings_with(|_, hwnd, _| {
        DestroyWindow(hwnd).unwrap();
        Some(policy(4))
    });
    if result.is_ok() || app.recycle_policy != policy(3) {
        return Err(Error::new(
            E_FAIL,
            "Closed settings requester published draft",
        ));
    }
    println!("native-recycle-settings-smoke: menu=true cancel=true invalid=true maintenance=true save=true autosave=true stale=true owner-closed=true dialog-injected=true");
    Ok(())
}
