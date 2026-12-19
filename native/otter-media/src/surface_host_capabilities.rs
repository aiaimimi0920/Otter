//! Bounded wire contract for Surface host-capability reports; no default full capability set, and callers may list only actual implementations.
use serde::Serialize;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    #[default]
    Declarative,
    Javascript,
    Shader,
    LoomRemote,
}
otter_core::impl_json_enum! {
    for Runtime {
        "declarative" => Declarative,
        "javascript" => Javascript,
        "shader" => Shader,
        "loom_remote" => LoomRemote,
    }
}
#[derive(Clone, Copy, Default, Serialize)]
pub struct Input {
    pub pointer: bool,
    pub hover: bool,
    pub touch: bool,
    pub keyboard: bool,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    api_version: &'static str,
    runtimes: Vec<Runtime>,
    nodes: Vec<String>,
    transports: Vec<String>,
    capabilities: Vec<String>,
    input: Input,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    Duplicate,
    Identifier,
}
fn list(values: &[String], limit: usize) -> Result<(), Error> {
    if values.len() > limit {
        return Err(Error::Limit);
    }
    for (index, value) in values.iter().enumerate() {
        if value.is_empty()
            || value.len() > 160
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
        {
            return Err(Error::Identifier);
        }
        if values[..index].contains(value) {
            return Err(Error::Duplicate);
        }
    }
    Ok(())
}
impl Report {
    pub fn supports(&self, runtime: Runtime) -> bool {
        self.runtimes.contains(&runtime)
    }
    pub fn new(
        runtimes: Vec<Runtime>,
        nodes: Vec<String>,
        transports: Vec<String>,
        capabilities: Vec<String>,
        input: Input,
    ) -> Result<Self, Error> {
        if runtimes.len() > 4 {
            return Err(Error::Limit);
        }
        for (index, runtime) in runtimes.iter().enumerate() {
            if runtimes[..index].contains(runtime) {
                return Err(Error::Duplicate);
            }
        }
        list(&nodes, 64)?;
        list(&transports, 16)?;
        list(&capabilities, 64)?;
        Ok(Self {
            api_version: "1.0",
            runtimes,
            nodes,
            transports,
            capabilities,
            input,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_never_implicitly_claims_browser_or_input_capabilities() {
        let report = Report::new(
            vec![Runtime::Declarative],
            vec!["text".into()],
            vec![],
            vec![],
            Input::default(),
        )
        .unwrap();
        let value = serde_json::to_value(report).unwrap();
        assert_eq!(value["runtimes"], serde_json::json!(["declarative"]));
        assert_eq!(value["apiVersion"], "1.0");
        assert_eq!(
            value["input"],
            serde_json::json!({"pointer":false,"hover":false,"touch":false,"keyboard":false})
        );
        assert_eq!(value["capabilities"], serde_json::json!([]));
    }
    #[test]
    fn duplicate_oversized_or_unsafe_reports_are_rejected() {
        assert!(Report::new(
            vec![Runtime::Declarative; 2],
            vec![],
            vec![],
            vec![],
            Input::default()
        )
        .is_err());
        let mut nodes: Vec<_> = (0..64).map(|index| format!("node-{index}")).collect();
        assert!(Report::new(vec![], nodes.clone(), vec![], vec![], Input::default()).is_ok());
        nodes.push("node-64".into());
        for nodes in [
            nodes,
            vec!["bad value".into()],
            vec!["x".repeat(161)],
            vec!["text".into(); 2],
        ] {
            assert!(Report::new(vec![], nodes, vec![], vec![], Input::default()).is_err());
        }
    }
}
