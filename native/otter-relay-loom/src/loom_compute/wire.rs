use super::{package::Manifest, Result, INVALID};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Poll<'a> {
    pub protocol: &'static str,
    pub loom_id: &'a str,
    pub device_id: &'a str,
    pub machine: &'a str,
    pub platform: &'a str,
    pub session: &'a str,
    pub seq: u64,
    pub grant_id: Option<&'a str>,
    pub status: &'static str,
    pub version: Option<&'a str>,
    pub code: Option<&'static str>,
    pub herdr: bool,
    pub sha256: Option<&'a str>,
    pub offset: Option<u64>,
    pub frame: Option<String>,
    pub reset: bool,
}

pub(super) struct Chunk {
    pub offset: u64,
    pub data: String,
}
otter_core::impl_json_object! {
    for Chunk (deny_unknown) {
        req "offset" => offset:u64,
        req "data" => data:String,
    }
}

pub(super) struct Reply {
    protocol: String,
    loom_id: String,
    device_id: String,
    session: String,
    seq: u64,
    pub enabled: bool,
    pub grant_id: Option<String>,
    pub batch: Option<String>,
    pub node_id: Option<String>,
    pub manifest: Option<Manifest>,
    pub chunk: Option<Chunk>,
    pub frame: Option<String>,
    pub package_error: Option<String>,
    pub tunnel_error: Option<String>,
}
otter_core::impl_json_object! {
    for Reply (deny_unknown) {
        req "protocol" => protocol:String, req "loomId" => loom_id:String,
        req "deviceId" => device_id:String, req "session" => session:String,
        req "seq" => seq:u64, req "enabled" => enabled:bool,
        def "grantId" => grant_id:Option<String>, def "batch" => batch:Option<String>,
        def "nodeId" => node_id:Option<String>, def "manifest" => manifest:Option<Manifest>,
        def "chunk" => chunk:Option<Chunk>, def "frame" => frame:Option<String>,
        def "packageError" => package_error:Option<String>, def "tunnelError" => tunnel_error:Option<String>,
    }
}

fn id(s: Option<&str>) -> bool {
    s.is_some_and(|s| {
        s.len() == 32
            && s.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    })
}
impl Poll<'_> {
    pub fn parse(&self, raw: &[u8]) -> Result<Reply> {
        let r: Reply = crate::json_utf8::from_slice(raw).map_err(|_| INVALID)?;
        if r.protocol != self.protocol
            || r.loom_id != self.loom_id
            || r.device_id != self.device_id
            || r.session != self.session
            || r.seq != self.seq
        {
            return Err(INVALID);
        }
        if r.enabled
            && (!id(r.grant_id.as_deref())
                || !id(r.batch.as_deref())
                || r.node_id.is_none()
                || self.grant_id.is_some() && self.grant_id != r.grant_id.as_deref()
                || r.chunk.as_ref().is_some_and(|c| {
                    Some(c.offset) != self.offset
                        || c.data.len() > 512 * 1024
                        || r.manifest.as_ref().map(|m| m.sha256.as_str()) != self.sha256
                })
                || r.package_error.is_some() && r.manifest.is_some()
                || r.frame
                    .as_ref()
                    .is_some_and(|f| f.len() > 1024 * 1024 || f.contains(['\n', '\r'])))
        {
            return Err(INVALID);
        }
        Ok(r)
    }
}

pub(super) fn machine(loom: &str) -> Result<String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetVolumeNameForVolumeMountPointW(mount: *const u16, out: *mut u16, len: u32) -> i32;
    }
    let mount = [67u16, 58, 92, 0];
    let mut out = [0u16; 64];
    // SAFETY: the mount is NUL-terminated and the output spans exactly len WCHARs.
    if unsafe {
        GetVolumeNameForVolumeMountPointW(mount.as_ptr(), out.as_mut_ptr(), out.len() as u32)
    } == 0
    {
        return Err("orch_otter_machine_unknown");
    }
    let name = String::from_utf16_lossy(&out);
    Ok(format!(
        "{:x}",
        Sha256::digest(format!(
            "orch.machine.v1\0{loom}\0{}",
            name.trim_end_matches('\0').to_ascii_lowercase()
        ))
    ))
}
