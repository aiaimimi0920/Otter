//! One registration per run. Poll only the signed session exchange pending external approval.
use super::{Fixture, Mode, Result, INVALID};
use crate::{
    device_identity::{valid_field, Identity},
    device_request_cancel::Cancel,
    device_session_attempt::Error as Protocol,
    device_session_client::{Client, Error as ClientError},
    live_relay_http::Control,
    loom_local_connection::{Connected, Error},
    loom_remote_connection::Document,
    session_file_write::Staged,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use rustls::{pki_types::CertificateDer, RootCertStore};
use std::{io::Write, time::Duration};

const RETRY: Duration = Duration::from_secs(2);

fn publish(f: &Fixture, id: &str, cancel: &Cancel) -> Result<()> {
    if !valid_field(id, 160)
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
    {
        return Err("unexpected Device identifier");
    }
    let out = f.stop.with_file_name("device.txt");
    Staged::prepare_stream(&out, cancel.flag(), |file, _| file.write_all(id.as_bytes()))
        .and_then(|stage| stage.commit_new(cancel.flag()))
        .map_err(|_| "Device approval handoff failed")?;
    Ok(())
}

fn paired(f: &Fixture, mut document: Document, cancel: &Cancel) -> Result<Connected> {
    let mut result = document
        .clone()
        .verify(cancel)
        .map_err(|_| "Loom verification failed")?
        .connect_new(&f.profile, cancel, "");
    match &result {
        Ok(_) | Err(Error::AwaitingApproval) => (),
        Err(Error::Store) => return Err("Device identity store unavailable"),
        _ => return Err("Device registration or first session failed"),
    }
    let saved = Document::load(&f.profile)
        .map_err(|_| "invalid Device association")?
        .ok_or("no Device association")?;
    let id = saved
        .device_id
        .as_deref()
        .ok_or("missing Device identifier")?;
    document.device_id = Some(id.to_owned());
    if document != saved {
        return Err("wrong Device association");
    }
    publish(f, id, cancel)?;
    while matches!(&result, Err(Error::AwaitingApproval)) && cancel.wait(RETRY) {
        result = document.clone().connect(&f.profile, cancel);
    }
    let connected = result.map_err(|_| "Device approval or session failed")?;
    if connected.session.device_id() != id {
        return Err("wrong authorized Device");
    }
    Ok(connected)
}

fn ephemeral(
    f: &Fixture,
    client: &Client,
    roots: RootCertStore,
    cancel: &Cancel,
) -> Result<Connected> {
    let mut identity = Identity::generate().map_err(|_| "ephemeral identity generation")?;
    let public = identity.public_key().map_err(|_| "ephemeral public key")?;
    let body = crate::json_utf8::to_vec(&otter_core::json_obj_lit! {
        "name" => std::env::var("COMPUTERNAME").map_err(|_| "missing computer name")?,
        "publicKey" => public,
        "password" => "",
    })
    .map_err(|_| INVALID)?;
    let (status, bytes) = client
        .post(
            "/v1/otter/connections/request",
            &body,
            cancel.flag(),
            &mut |h| cancel.install(h),
        )
        .map_err(|_| "Device registration exchange failed")?;
    cancel.clear();
    if status != 201 {
        return Err("Device registration rejected");
    }
    let reply: serde_json::Value =
        crate::json_utf8::from_slice(&bytes).map_err(|_| "invalid registration response")?;
    let id = reply["connection"]["deviceId"]
        .as_str()
        .ok_or("missing Device identifier")?;
    identity.bind(id).map_err(|_| "invalid Device identifier")?;
    publish(f, id, cancel)?;
    let session = loop {
        let result = client.issue_once(&identity, cancel.flag(), |h| cancel.install(h));
        cancel.clear();
        match result {
            Ok(session) if session.device_id() == id => break session,
            Err(ClientError::Protocol(Protocol::PendingApproval)) if cancel.wait(RETRY) => continue,
            _ => return Err("Device approval or signed session failed"),
        }
    };
    let name = Control::new(client, &session, cancel)
        .loom_account(&f.loom_id)
        .map_err(|_| "wrong Loom connection")?
        .unwrap_or_default();
    Ok(Connected {
        origin: f.origin.clone(),
        profile: f.profile.clone(),
        loom_id: f.loom_id.clone(),
        session,
        roots,
        name,
    })
}

pub(super) fn connect(f: &Fixture, mode: Mode, cancel: &Cancel) -> Result<Connected> {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from(
            STANDARD.decode(&f.ca).map_err(|_| INVALID)?,
        ))
        .map_err(|_| "invalid joint CA")?;
    let document = Document {
        schema_version: 1,
        origin: f.origin.clone(),
        loom_id: f.loom_id.clone(),
        device_id: None,
        certificate_pem: format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            f.ca
        ),
    };
    let client = document
        .pinned_client(cancel)
        .map_err(|_| "pinned Loom identity failed")?;
    match mode {
        Mode::Ephemeral => ephemeral(f, &client, roots, cancel),
        Mode::Paired => {
            let mut connected = paired(f, document, cancel)?;
            // Keep worker and locale traffic restricted to the single joint CA, not public roots.
            connected.roots = roots;
            Ok(connected)
        }
    }
}
