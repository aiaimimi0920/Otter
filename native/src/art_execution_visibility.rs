//! v3 signs default visibility together with the original ports; strict v2 reading, execution permissions, and package-resource budgets stay unchanged.
use super::*;
use serde::Serialize;
pub(crate) const PROTOCOL: &str = "loom.art.local.package.v3";
pub(crate) const DOMAIN: &[u8] = b"loom.art.local.package.v3\0";
pub(crate) const PREPARE: &str = "loom.art.local.prepare-package.v3";
pub(crate) const ROUTE: &str = "/v3/art/local/prepare-package";
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Visibility {
    pub inputs: Vec<bool>,
    pub outputs: Vec<bool>,
}
otter_core::impl_json_object! {
    for Visibility (deny_unknown) {
        req "inputs" => inputs: Vec<bool>,
        req "outputs" => outputs: Vec<bool>,
    }
}
impl Visibility {
    pub(crate) fn validate(&self, ports: &ports::Ports) -> Result<(), Error> {
        ports.validate()?;
        if self.inputs.len() != ports.inputs.len() || self.outputs.len() != ports.outputs.len() {
            return Err(Error::Source);
        }
        if otter_core::json_utf8::to_vec(&(ports, self))
            .map_err(|_| Error::Wire)?
            .len()
            > 8 * 1024
        {
            return Err(Error::Limit);
        }
        Ok(())
    }
    pub(crate) fn visible(&self, ports: &ports::Ports, name: &str, input: bool) -> bool {
        let (ports, values) = if input {
            (&ports.inputs, &self.inputs)
        } else {
            (&ports.outputs, &self.outputs)
        };
        ports
            .iter()
            .position(|port| port.name == name)
            .and_then(|i| values.get(i))
            .copied()
            .unwrap_or(true)
    }
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Package {
    pub protocol_version: String,
    pub package: super::Package,
    pub ports: ports::Ports,
    pub visibility: Visibility,
}
otter_core::impl_json_object! {
    for Package (deny_unknown) {
        req "protocolVersion" => protocol_version: String,
        req "package" => package: super::Package,
        req "ports" => ports: ports::Ports,
        req "visibility" => visibility: Visibility,
    }
}
impl Package {
    pub(crate) fn verify(bytes: &[u8], issuer: Issuer<'_>) -> Result<Self, Error> {
        let payload = signed_payload(bytes, issuer, DOMAIN)?;
        let proof: Self = crate::json_utf8::from_slice(&payload).map_err(|_| Error::Wire)?;
        if proof.protocol_version != PROTOCOL {
            return Err(Error::Wire);
        }
        proof.package.validate()?;
        proof.visibility.validate(&proof.ports)?;
        Ok(proof)
    }
}
