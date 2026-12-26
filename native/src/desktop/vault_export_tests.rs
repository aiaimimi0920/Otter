//! Unit tests for pure-local Vault Markdown direct export: atomic no-overwrite, PNG/WebP,
//! template substitution, and directory boundary validation.
use super::*;
use std::fs;

struct TempVault(PathBuf);

impl TempVault {
    fn new() -> Self {
        let id = unsafe { windows::Win32::System::Com::CoCreateGuid().unwrap() };
        let path = std::env::temp_dir().join(format!("otter-vault-test-{id:?}"));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempVault {
    fn drop(&mut self) {
        if let Ok(entries) = fs::read_dir(&self.0) {
            for e in entries.flatten() {
                let _ = fs::remove_file(e.path());
            }
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn sample_image() -> Image {
    Image {
        width: 32,
        height: 24,
        pixels: [20, 120, 220, 255].repeat(32 * 24).into(),
    }
}

fn execute_export(
    prefs: &VaultExportPrefs,
    stem: &str,
    payload: Payload,
    cancel: &AtomicBool,
) -> Result<(PathBuf, String), String> {
    publish(stage_export(prefs, stem, payload, cancel)?, prefs, true)
}

#[test]
fn forced_review_refuses_raw_card_without_launching_export() {
    use crate::desktop::{document_window::DocumentWindow, workspace_window_fixture as fixture};
    fixture::with_private_input_desktop(|| unsafe {
        let dir = TempVault::new();
        let doc =
            DocumentWindow::create(fixture::register(), State::new(None, false).unwrap(), false)
                .unwrap();
        let state = &doc.state;
        state.vault_export_prefs.borrow_mut().directory = dir.0.to_str().unwrap().into();
        let mut policy = state.pin_interaction.get();
        policy.force_redaction = true;
        state.pin_interaction.set(policy);
        assert!(
            state.lifetime.owns(doc.window.0)
                && !state.modals.blocked()
                && !state.session_end.paused()
        );
        assert!(state.vault_export_prefs.borrow().validate().is_ok());
        let copies = clipboard::capture_extension_copy(|| {
            assert!(!start_image(
                doc.window.0,
                state,
                sample_image(),
                POINT::default(),
                &state.unit_id,
                None
            ));
            shutdown();
        });
        assert!(copies.is_empty());
        assert_eq!(dir.0.read_dir().unwrap().count(), 0);
    });
}

#[test]
fn policy_or_destination_change_drops_unpublished_bytes() {
    let dir = TempVault::new();
    let prefs = VaultExportPrefs {
        directory: dir.0.to_str().unwrap().into(),
        ..Default::default()
    };
    for (current, allowed) in [(&prefs, false), (&VaultExportPrefs::default(), true)] {
        let stage = stage_export(
            &prefs,
            "secret",
            Payload::Flat(sample_image()),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert!(!dir.0.join("secret.png").exists());
        assert!(publish(stage, current, allowed).is_err());
        assert_eq!(dir.0.read_dir().unwrap().count(), 0);
    }
}

#[test]
fn writes_png_and_webp_atomically_without_overwrite_and_formats_markdown() {
    let dir = TempVault::new();
    let cancel = AtomicBool::new(false);

    let png_prefs = VaultExportPrefs {
        directory: dir.0.to_str().unwrap().to_owned(),
        template: "![[{{name}}]]".into(),
        format: VaultImageFormat::Png,
    };
    let (p1, md1) = execute_export(
        &png_prefs,
        "Otter_Vault",
        Payload::Flat(sample_image()),
        &cancel,
    )
    .unwrap();
    let (p2, md2) = execute_export(
        &png_prefs,
        "Otter_Vault",
        Payload::Flat(sample_image()),
        &cancel,
    )
    .unwrap();
    assert_ne!(
        p1, p2,
        "second export must auto-disambiguate, never overwrite"
    );
    assert_eq!(&fs::read(&p1).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(&fs::read(&p2).unwrap()[..8], b"\x89PNG\r\n\x1a\n");
    let n1 = p1.file_name().unwrap().to_str().unwrap();
    let n2 = p2.file_name().unwrap().to_str().unwrap();
    assert_eq!(md1, format!("![[{n1}]]"));
    assert_eq!(md2, format!("![[{n2}]]"));

    let webp_prefs = VaultExportPrefs {
        directory: dir.0.to_str().unwrap().to_owned(),
        template: otter_core::wave3_prefs::VAULT_PRESET_MARKDOWN.into(),
        format: VaultImageFormat::Webp,
    };
    let (pw, mdw) = execute_export(
        &webp_prefs,
        "Note_Shot",
        Payload::Flat(sample_image()),
        &cancel,
    )
    .unwrap();
    let webp_bytes = fs::read(&pw).unwrap();
    assert_eq!(&webp_bytes[..4], b"RIFF");
    assert_eq!(&webp_bytes[8..12], b"WEBP");
    let nw = pw.file_name().unwrap().to_str().unwrap();
    let sw = pw.file_stem().unwrap().to_str().unwrap();
    assert_eq!(mdw, format!("![{sw}](./assets/{nw})"));
}

#[test]
fn vault_links_cannot_be_closed_by_a_window_title() {
    let dir = TempVault::new();
    let cancel = AtomicBool::new(false);
    for (wiki, template) in [
        (true, "![[{{name}}]]"),
        (false, otter_core::wave3_prefs::VAULT_PRESET_MARKDOWN),
    ] {
        let prefs = VaultExportPrefs {
            directory: dir.0.to_str().unwrap().into(),
            template: template.into(),
            ..Default::default()
        };
        let (path, md) = execute_export(
            &prefs,
            "截图 ]](x)#^%20",
            Payload::Flat(sample_image()),
            &cancel,
        )
        .unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        let stem = path.file_stem().unwrap().to_str().unwrap();
        assert!(path.is_file() && name.starts_with("截图"));
        assert!(
            !name.contains([' ', ']', '(', ')', '#', '^', '%']),
            "{name}"
        );
        assert_eq!(
            md,
            if wiki {
                format!("![[{name}]]")
            } else {
                format!("![{stem}](./assets/{name})")
            }
        );
    }
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 2);
}

#[test]
fn rejects_relative_traversal_unc_and_unconfigured_vault_directories() {
    let cancel = AtomicBool::new(false);
    for dir in [
        "",
        "relative\\assets",
        r"C:\Vault\..\escape",
        r"\\server\share\vault",
        r"C:\this-folder-does-not-exist-otter-w36",
    ] {
        let prefs = VaultExportPrefs {
            directory: dir.into(),
            ..Default::default()
        };
        assert!(
            execute_export(&prefs, "shot", Payload::Flat(sample_image()), &cancel).is_err(),
            "expected error for vault dir {dir:?}"
        );
    }
}
