//! Child of Loom's real HTTPS fixture, exercising Otter's profile owner and receipt on a hidden desktop.
use super::*;
use crate::{
    device_authorization_lease::Grant,
    device_identity::Identity,
    device_session_client::Client,
    loom_pin_interaction_protocol::{Report, PROTOCOL},
    settings_source::Source,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use otter_core::pin_interaction_policy::PinDoubleClickAction as Action;
use serde::Deserialize;
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
    time::{Duration, Instant},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Input {
    origin: String,
    certificate: String,
    loom_id: String,
    identity: serde_json::Value,
    profile: PathBuf,
    phases: PathBuf,
    receiver: String,
    rounds: usize,
}

fn application(profile: &Path) -> Application {
    unsafe {
        let instance = crate::desktop::workspace_window_fixture::register();
        let state = State::new(None, false).unwrap();
        let window = DocumentWindow::create(instance, state, false).unwrap();
        let mut app = Application::new(instance, window);
        let source = Source::new(profile.to_owned(), std::fs::read(profile).unwrap()).unwrap();
        app.install_startup_settings(source).unwrap();
        app.install_profile_target(Some(profile.to_owned()));
        app
    }
}

#[test]
#[ignore = "child of Loom otter_pin_interaction_native_joint_real_https"]
fn loom_pin_interaction_receiver_joint() {
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    std::io::stdin().take(8_193).read_to_end(&mut raw).unwrap();
    assert!(raw.len() <= 8_192);
    let input: Input = serde_json::from_slice(&raw).expect("fixture input");
    let url = url::Url::parse(&input.origin).unwrap();
    assert_eq!(url.scheme(), "https");
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(
            STANDARD.decode(&input.certificate).unwrap(),
        ))
        .unwrap();
    let client = Client::new(
        &input.origin,
        roots,
        vec![std::net::SocketAddr::from((
            [127, 0, 0, 1],
            url.port().unwrap(),
        ))],
    )
    .unwrap();
    let identity = Identity::parse(&serde_json::to_vec(&input.identity).unwrap()).unwrap();
    let session = client
        .issue_once(&identity, &AtomicBool::new(false), |_| {})
        .unwrap();
    let mut grant = Grant::new(session);
    let now = || crate::desktop::surface_windows::now_ms().unwrap();
    let _apartment = unsafe { crate::desktop::Apartment::new().unwrap() };
    let mut app = application(&input.profile);
    let mut generation = None;
    let mut result = None;
    for i in 0..input.rounds {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !input.phases.join(format!("run-{i}")).exists() {
            assert!(Instant::now() < deadline, "timed out waiting for phase {i}");
            std::thread::sleep(Duration::from_millis(10));
        }
        let settings = app.naming_document.pin_interaction().unwrap();
        assert_eq!(
            app.documents[0].state.force_redaction(),
            settings.policy.force_redaction
        );
        assert_eq!(
            app.documents[0].state.pin_interaction.get(),
            settings.policy
        );
        let report = Report {
            protocol: PROTOCOL,
            receiver_id: input.receiver.clone(),
            receiver_generation: generation.take(),
            revision: settings.revision,
            policy: settings.policy,
            supported_double_click_actions: Action::ALL,
            result: result.take(),
        };
        let lease = grant.lease(&input.origin, now()).unwrap();
        let snapshot = lease
            .control(&client)
            .unwrap()
            .report_pin_interaction(&input.loom_id, &report)
            .unwrap();
        generation = Some(snapshot.receiver_generation.clone());
        if let Some(request) = snapshot.request {
            let source = format!(
                "{}|{}|{}",
                input.loom_id,
                lease.device_id(),
                snapshot.receiver_generation
            );
            let until = Instant::now()
                + Duration::from_millis(
                    request
                        .valid_for_ms
                        .min(request.expires_at.saturating_sub(now())),
                );
            let mut save = app
                .start_pin_interaction_save(
                    source,
                    request,
                    until,
                    Arc::new(AtomicBool::new(false)),
                    Arc::new(lease),
                )
                .unwrap_or_else(|receipt| panic!("pin save rejected: {}", receipt.code));
            let receipt = loop {
                if let Some(receipt) = save.poll(&mut app) {
                    break receipt;
                }
                assert!(Instant::now() < until, "pin settings publication timed out");
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(receipt.status, "applied");
            let installed = app.naming_document.pin_interaction().unwrap();
            assert_eq!(
                app.documents[0].state.pin_interaction.get(),
                installed.policy
            );
            assert_eq!(receipt.applied_revision, Some(installed.revision));
            result = Some(receipt);
        }
        std::fs::write(input.phases.join(format!("done-{i}")), b"done").unwrap();
    }
}
