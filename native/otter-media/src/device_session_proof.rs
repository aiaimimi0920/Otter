//! Device-challenge identity checks/mainline-compatible signatures; no HTTP or automatic retries/approval.
use crate::device_identity::{valid_field, Identity};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use ring::rand::{SecureRandom, SystemRandom};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    Json,
    Identity,
    Challenge,
    Random,
    Sign,
}
struct Challenge {
    challenge_id: String,
    device_id: String,
    challenge: String,
}
otter_core::impl_json_object! {
    for Challenge (allow_unknown) {
        req "challengeId" => challenge_id: String,
        req "deviceId" => device_id: String,
        req "challenge" => challenge: String,
    }
}

pub fn create(identity: &Identity, body: &[u8]) -> Result<Vec<u8>, Error> {
    let mut nonce = [0u8; 24];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| Error::Random)?;
    create_with_nonce(identity, body, &URL_SAFE_NO_PAD.encode(nonce))
}
fn create_with_nonce(identity: &Identity, body: &[u8], nonce: &str) -> Result<Vec<u8>, Error> {
    if body.len() > 256 * 1024 {
        return Err(Error::Limit);
    }
    let challenge: Challenge = crate::json_utf8::from_slice(body).map_err(|_| Error::Json)?;
    let device = identity.device_id().ok_or(Error::Identity)?;
    if device != challenge.device_id {
        return Err(Error::Identity);
    }
    if !valid_field(&challenge.challenge_id, 160)
        || !valid_field(&challenge.challenge, 4096)
        || !valid_field(nonce, 128)
    {
        return Err(Error::Challenge);
    }
    let message = format!(
        "loom.device-session.v1\n{device}\n{}\n{}\n{nonce}",
        challenge.challenge_id, challenge.challenge
    );
    let signature = identity.sign(message.as_bytes()).map_err(|_| Error::Sign)?;
    otter_core::json_utf8::to_vec(&otter_core::json_obj_lit! {
        "deviceId" => device,
        "challengeId" => challenge.challenge_id,
        "clientNonce" => nonce,
        "signature" => STANDARD.encode(signature),
    })
    .map_err(|_| Error::Json)
}

#[cfg(test)]
#[path = "device_session_proof_tests.rs"]
mod tests;
