//! Prerender contract for declarative scenes; parses data only, without executing scripts, reading resources, or claiming nodes are drawable.
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
pub const MAX_NODES: usize = 2048;
pub const MAX_DEPTH: usize = 32;
pub const MAX_BYTES: usize = 1024 * 1024;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    View,
    Row,
    Column,
    Stack,
    Grid,
    Scroll,
    Text,
    Image,
    Icon,
    Button,
    Input,
    Textarea,
    Number,
    Slider,
    Switch,
    Select,
    Progress,
    Divider,
    Spacer,
}
otter_core::impl_json_enum! {
    for Kind {
        "view" => View,
        "row" => Row,
        "column" => Column,
        "stack" => Stack,
        "grid" => Grid,
        "scroll" => Scroll,
        "text" => Text,
        "image" => Image,
        "icon" => Icon,
        "button" => Button,
        "input" => Input,
        "textarea" => Textarea,
        "number" => Number,
        "slider" => Slider,
        "switch" => Switch,
        "select" => Select,
        "progress" => Progress,
        "divider" => Divider,
        "spacer" => Spacer,
    }
}
#[derive(Debug)]
pub struct Node {
    id: String,
    kind: Kind,
    props: Map<String, Value>,
    layout: Map<String, Value>,
    style: Map<String, Value>,
    accessibility: Map<String, Value>,
    events: BTreeMap<String, String>,
    children: Vec<Node>,
    button_style: std::sync::OnceLock<Map<String, Value>>,
    textarea_style: std::sync::OnceLock<Map<String, Value>>,
    // Local presentation projection: hide unresolved resources; retain separate alternative content when an inline source exists without pixels.
    image_unresolved: bool,
    image_placeholder: bool,
    // Written only by explicit JS presentation frames after private dimension validation; ordinary declarative input cannot claim pixels already exist.
    canvas_size: Option<[u32; 2]>,
}
// Loom serializes four absent optional properties as null; treat only those as empty objects, without relaxing other types or collections.
struct OptionalMapSeed;
impl<'de> serde::de::DeserializeSeed<'de> for OptionalMapSeed {
    type Value = Map<String, Value>;
    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        Ok(<Option<Map<String, Value>> as serde::Deserialize>::deserialize(d)?.unwrap_or_default())
    }
}
otter_core::impl_json_object! {
    for Node (allow_unknown) {
        req "id" => id: String,
        req "type" => kind: Kind,
        def "props" => props: Map<String, Value> [seed OptionalMapSeed],
        def "layout" => layout: Map<String, Value> [seed OptionalMapSeed],
        def "style" => style: Map<String, Value> [seed OptionalMapSeed],
        def "accessibility" => accessibility: Map<String, Value> [seed OptionalMapSeed],
        def "events" => events: BTreeMap<String, String>,
        def "children" => children: Vec<Node>,
    }
    skip { button_style, textarea_style, image_unresolved, image_placeholder, canvas_size }
}
impl Node {
    pub fn canvas_size(&self) -> Option<[u32; 2]> {
        self.canvas_size
    }
    /// Classify only the inline source category of legacy imageSource, without parsing, downloading, or claiming decodability.
    pub fn inline_image_source(&self) -> Option<&str> {
        if self.kind != Kind::Image
            || self
                .props
                .get("resourceId")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.is_empty())
        {
            return None;
        }
        self.props
            .get("src")
            .and_then(Value::as_str)
            .filter(|src| src.starts_with("data:image/"))
    }
    pub fn image_placeholder(&self) -> bool {
        self.image_placeholder
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn kind(&self) -> Kind {
        self.kind
    }
    pub fn props(&self) -> &Map<String, Value> {
        &self.props
    }
    pub fn visible(&self) -> bool {
        !self.image_unresolved && self.props.get("visible") != Some(&Value::Bool(false))
    }
    pub fn visible_children(&self) -> impl DoubleEndedIterator<Item = &Node> {
        self.children
            .iter()
            .filter(|child| !matches!(self.kind, Kind::Icon | Kind::Image) && child.visible())
    }
    pub fn visible_node(&self, id: &str) -> Option<&Self> {
        if self.id() == id {
            Some(self)
        } else {
            self.visible_children().find_map(|n| n.visible_node(id))
        }
    }
    pub fn layout(&self) -> &Map<String, Value> {
        if self.kind == Kind::Switch {
            return crate::surface_node_defaults::switch_properties();
        }
        if self.kind == Kind::Icon {
            return crate::surface_node_defaults::icon_layout();
        }
        if self.kind == Kind::Progress {
            return crate::surface_node_defaults::progress_layout();
        }
        if self.kind == Kind::Divider {
            crate::surface_node_defaults::divider_layout()
        } else {
            &self.layout
        }
    }
    /// Missing values or values outside the length allowlist return to layout defaults rather than executing as raw expressions.
    pub fn layout_length(&self, key: &str) -> Option<crate::surface_length::Length> {
        crate::surface_length::Length::parse(self.layout().get(key)?)
    }
    pub fn style_length(&self, key: &str) -> Option<crate::surface_length::Length> {
        crate::surface_length::Length::parse(self.style().get(key)?)
    }
    pub fn style(&self) -> &Map<String, Value> {
        if self.kind == Kind::Textarea {
            return self
                .textarea_style
                .get_or_init(|| crate::surface_textarea::style(&self.style));
        }
        if self.kind == Kind::Switch {
            return crate::surface_node_defaults::switch_properties();
        }
        if self.kind == Kind::Icon {
            return crate::surface_node_defaults::icon_style();
        }
        if self.kind == Kind::Button {
            return self.button_style.get_or_init(|| {
                crate::surface_button::style(
                    &self.style,
                    self.props.get("disabled") == Some(&Value::Bool(true)),
                )
            });
        }
        if self.kind == Kind::Progress {
            return crate::surface_node_defaults::progress_style();
        }
        if self.kind == Kind::Divider {
            crate::surface_node_defaults::divider_style()
        } else {
            &self.style
        }
    }
    pub fn accessibility(&self) -> &Map<String, Value> {
        &self.accessibility
    }
    pub fn explicit_style(&self, key: &str) -> bool {
        self.style.contains_key(key)
    }
    pub fn events(&self) -> &BTreeMap<String, String> {
        &self.events
    }
    pub fn children(&self) -> &[Node] {
        &self.children
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Limit,
    Json,
    Identity,
    Duplicate,
    Runtime,
}
#[derive(Debug)]
pub struct Scene {
    root: Node,
    count: usize,
}
impl Scene {
    pub fn set_canvas_sizes(&mut self, sizes: &HashMap<String, [u32; 2]>) {
        fn visit(node: &mut Node, sizes: &HashMap<String, [u32; 2]>) {
            node.canvas_size = sizes.get(node.id()).copied();
            for child in &mut node.children {
                visit(child, sizes);
            }
        }
        visit(&mut self.root, sizes);
    }
    /// Project only image availability, without changing original properties/resource identifiers or authorization; ordinary parse retains strict measurement semantics.
    pub fn with_image_availability(mut self, mut available: impl FnMut(&str) -> bool) -> Self {
        fn visit(node: &mut Node, available: &mut impl FnMut(&str) -> bool) {
            if node.kind == Kind::Image {
                let ready = available(&node.id);
                node.image_placeholder = !ready && node.inline_image_source().is_some();
                node.image_unresolved = !ready && !node.image_placeholder;
            }
            for child in &mut node.children {
                visit(child, available);
            }
        }
        // parse already limits depth and total nodes; do not retain a second tree or copy JSON/pixels.
        visit(&mut self.root, &mut available);
        self
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err(Error::Limit);
        }
        let root: Node = crate::json_utf8::from_slice(bytes).map_err(|_| Error::Json)?;
        let mut ids = HashSet::new();
        let mut pending = vec![(&root, 1)];
        while let Some((node, depth)) = pending.pop() {
            if depth > MAX_DEPTH || ids.len() >= MAX_NODES {
                return Err(Error::Limit);
            }
            if !identifier(&node.id) {
                return Err(Error::Identity);
            }
            if !ids.insert(node.id.as_str()) {
                return Err(Error::Duplicate);
            }
            if node.events.len() > 32
                || [&node.props, &node.layout, &node.style, &node.accessibility]
                    .iter()
                    .any(|map| map.len() > 128)
            {
                return Err(Error::Limit);
            }
            if node
                .events
                .iter()
                .any(|(event, action)| !identifier(event) || !identifier(action))
            {
                return Err(Error::Identity);
            }
            // Preserve unknown properties for per-node parsers; bounded data does not make CSS, resource paths, or actions trustworthy.
            pending.extend(node.children.iter().map(|child| (child, depth + 1)));
        }
        let count = ids.len();
        Ok(Self { root, count })
    }
    pub fn root(&self) -> &Node {
        &self.root
    }
    pub fn node_count(&self) -> usize {
        self.count
    }
}
fn identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 && !value.chars().any(char::is_control)
}
#[cfg(test)]
#[path = "surface_scene_tests.rs"]
mod tests;
