//! The publisher signs the same five-element JSON tuple for Loom and Otter.
//! Support for the private Otter stdio interface is checked separately by probe.
use super::{json_utf8, File, Read, Result, DIGEST, ROLLBACK};
use base64::{engine::general_purpose::STANDARD, Engine};
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::Serialize;
use sha2::{Digest, Sha256};

const INVALID: &str = "orch_package_invalid";
const PROTOCOL: &str = "orch.loom-node.v1";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(in crate::loom_compute) struct Manifest {
    pub(super) protocol: String,
    pub(in crate::loom_compute) platform: String,
    pub(in crate::loom_compute) version: String,
    pub(in crate::loom_compute) size: u64,
    pub(in crate::loom_compute) sha256: String,
    pub(super) signature: String,
}
otter_core::impl_json_object! {
    for Manifest (deny_unknown) {
        req "protocol" => protocol: String,
        req "platform" => platform: String,
        req "version" => version: String,
        req "size" => size: u64,
        req "sha256" => sha256: String,
        req "signature" => signature: String,
    }
}

pub(super) fn publisher(raw: &str) -> Result<[u8; 32]> {
    let bad = "orch_package_key_missing";
    if raw.len() != 44 {
        return Err(bad);
    }
    let key: [u8; 32] = STANDARD
        .decode(raw)
        .map_err(|_| bad)?
        .try_into()
        .map_err(|_| bad)?;
    if key == [0; 32] {
        return Err(bad);
    }
    Ok(key)
}

impl Manifest {
    // Loom accepts only three canonical numeric components below 10^9;
    // pre-releases, build metadata, signs and leading zeroes are not aliases.
    fn version(&self) -> Result<[u32; 3]> {
        let mut digits = self.version.split('.');
        let mut version = [0; 3];
        for component in &mut version {
            let s = digits.next().ok_or(INVALID)?;
            if s.is_empty()
                || s.len() > 9
                || (s.len() > 1 && s.starts_with('0'))
                || !s.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(INVALID);
            }
            *component = s.parse().map_err(|_| INVALID)?;
        }
        if digits.next().is_some() {
            return Err(INVALID);
        }
        Ok(version)
    }

    pub(super) fn verify(&self, key: &[u8; 32]) -> Result<()> {
        if self.protocol != PROTOCOL
            || self.platform != "windows-x86_64"
            || !cfg!(target_arch = "x86_64")
        {
            return Err("orch_package_incompatible");
        }
        self.version()?;
        if !(1..=64 * 1024 * 1024).contains(&self.size)
            || self.sha256.len() != 64
            || !self
                .sha256
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            || self.signature.len() != 88
        {
            return Err(INVALID);
        }
        let data = json_utf8::to_vec(&(
            PROTOCOL,
            &self.platform,
            &self.version,
            self.size,
            &self.sha256,
        ))
        .map_err(|_| INVALID)?;
        let signature = STANDARD.decode(&self.signature).map_err(|_| INVALID)?;
        UnparsedPublicKey::new(&ED25519, key)
            .verify(&data, &signature)
            .map_err(|_| "orch_package_signature_invalid")
    }

    pub(super) fn require_at_least(&self, saved: &Self) -> Result<()> {
        if self.version()? < saved.version()?
            || (self.version == saved.version
                && (self.sha256 != saved.sha256 || self.size != saved.size))
        {
            return Err(ROLLBACK);
        }
        Ok(())
    }

    pub(super) fn verify_binary(&self, file: &File) -> Result<()> {
        if file.metadata().map_err(|_| DIGEST)?.len() != self.size {
            return Err(DIGEST);
        }
        let mut hash = Sha256::new();
        let n = std::io::copy(&mut file.take(self.size + 1), &mut hash).map_err(|_| DIGEST)?;
        if n != self.size || format!("{:x}", hash.finalize()) != self.sha256 {
            return Err(DIGEST);
        }
        Ok(())
    }
}
