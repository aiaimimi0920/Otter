//! Edit-node contract digest: ignore only the root's authoritative value; other property or subtree changes invalidate old intent.
use crate::surface_scene::Node;
use ring::digest::{Context, SHA256};
use serde::{ser::SerializeMap, Serialize, Serializer};
use std::io::{self, Write};

struct HashWriter(Context);
impl Write for HashWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub fn fingerprint(node: &Node) -> Result<[u8; 32], serde_json::Error> {
    calculate(node, true)
}
pub fn full_fingerprint(node: &Node) -> Result<[u8; 32], serde_json::Error> {
    calculate(node, false)
}
fn calculate(node: &Node, ignore_value: bool) -> Result<[u8; 32], serde_json::Error> {
    let mut output = HashWriter(Context::new(&SHA256));
    encode(&mut output, node, ignore_value)?;
    Ok(output
        .0
        .finish()
        .as_ref()
        .try_into()
        .expect("SHA256 length"))
}
struct FilteredProps<'a> {
    props: &'a serde_json::Map<String, serde_json::Value>,
    ignore_value: bool,
}
impl Serialize for FilteredProps<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let len =
            self.props.len() - usize::from(self.ignore_value && self.props.contains_key("value"));
        let mut map = serializer.serialize_map(Some(len))?;
        for (key, val) in self.props {
            if self.ignore_value && key == "value" {
                continue;
            }
            map.serialize_entry(key, val)?;
        }
        map.end()
    }
}

fn encode(output: &mut HashWriter, node: &Node, root: bool) -> Result<(), serde_json::Error> {
    // Fixed field order, structural lengths, and JSON encoding avoid concatenation ambiguity; streaming hashes do not copy the entire scene.
    let props = FilteredProps {
        props: node.props(),
        ignore_value: root,
    };
    otter_core::json_utf8::to_dyn_writer(
        output,
        &(
            node.id(),
            node.kind() as u8,
            props,
            node.layout(),
            node.style(),
            node.accessibility(),
            node.events(),
            node.children().len(),
        ),
    )?;
    for child in node.children() {
        encode(output, child, false)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface_scene::Scene;
    fn hash(value: serde_json::Value) -> [u8; 32] {
        fingerprint(Scene::parse(value.to_string().as_bytes()).unwrap().root()).unwrap()
    }
    #[test]
    fn surface_edit_contract_ignores_only_root_value() {
        let source = serde_json::json!({"id":"a","type":"textarea","props":{"value":"first","maxLength":8},"events":{"input":"edit"},"children":[{"id":"child","type":"text","props":{"value":"child value"}}]});
        let mut next = source.clone();
        next["props"]["value"] = "authoritative update".into();
        assert_eq!(hash(source.clone()), hash(next.clone()));
        next["children"][0]["props"]["value"] = "changed".into();
        assert_ne!(hash(source.clone()), hash(next));
        for (key, value) in [
            ("props", serde_json::json!({"maxLength":9})),
            ("style", serde_json::json!({"color":"red"})),
            ("layout", serde_json::json!({"width":200})),
            ("accessibility", serde_json::json!({"label":"new"})),
            ("events", serde_json::json!({"input":"other"})),
        ] {
            let mut next = source.clone();
            next[key] = value;
            assert_ne!(hash(source.clone()), hash(next));
        }
    }
}
