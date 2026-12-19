//! Deletion preserves unmoved objects' original layers; reassign order only for actual reordering, appending new objects after the original maximum.
use super::*;
use std::collections::HashMap;

/// Random access for callers that retain a plan independently of the editor.
pub struct Plan {
    values: HashMap<String, Value>,
}
impl Plan {
    pub fn new<'a>(editor: &Editor, old: impl Iterator<Item = &'a Value>) -> Self {
        let values = editor
            .elements()
            .iter()
            .zip(layers(editor, old).0)
            .map(|(stroke, z)| (stroke.annotation_id().to_owned(), z))
            .collect();
        Self { values }
    }
    pub fn value(&self, id: &str, index: usize) -> Value {
        self.values.get(id).cloned().unwrap_or_else(|| json!(index))
    }
}

/// Both writers consume layers once, in editor order. An empty plan means renumber.
pub(crate) struct Layers(Vec<Value>);
impl Layers {
    pub(crate) fn take(&mut self, index: usize) -> Value {
        if self.0.is_empty() {
            index.into()
        } else {
            self.0[index].take()
        }
    }
}

pub(crate) fn layers<'a>(editor: &Editor, old: impl Iterator<Item = &'a Value>) -> Layers {
    let ordered = old
        .filter_map(|v| {
            let z = &v["zIndex"];
            let number = z
                .as_f64()
                .filter(|v| v.is_finite() && v.abs() <= 1_000_000.0)?;
            Some((v["id"].as_str()?, number, z))
        })
        .enumerate()
        .collect();
    resolve(editor, ordered)
}

fn resolve(editor: &Editor, ordered: Vec<(usize, (&str, f64, &Value))>) -> Layers {
    let mut keys: Vec<u128> = ordered
        .iter()
        .enumerate()
        .map(|(idx, (ia, a))| {
            ((otter_core::sort::f64_total_key(a.1) as u128) << 64)
                | ((*ia as u64 as u128) << 32)
                | (idx as u128)
        })
        .collect();
    otter_core::sort::u128s(&mut keys);
    let mut ranks = HashMap::with_capacity(ordered.len());
    for (rank, key) in keys.into_iter().enumerate() {
        let (_, (id, number, value)) = ordered[key as u32 as usize];
        ranks.insert(id, (rank, number, value));
    }
    // Deleted objects still reserve their layers. With no original, no ID index is needed.
    let mut max = ranks.values().map(|entry| entry.1).fold(-1.0, f64::max);
    let mut values = Vec::with_capacity(editor.elements().len());
    let mut last = 0;
    for (index, stroke) in editor.elements().iter().enumerate() {
        let (rank, z) = if let Some(&(rank, _, value)) = ranks.get(stroke.annotation_id()) {
            (rank, value.clone())
        } else if let Some((number, rank)) = stroke.annotation_layer() {
            max = max.max(number);
            (rank, number.into())
        } else {
            continue;
        };
        // A known object after an insertion, or a lower rank, is a real reorder.
        if values.len() != index || rank < last {
            return Layers(Vec::new());
        }
        values.push(z);
        last = rank;
    }
    let added = editor.elements().len() - values.len();
    let mut next = max + 1.0;
    if added > 0 && next + added as f64 - 1.0 > 1_000_000.0 {
        return Layers(Vec::new());
    }
    for _ in 0..added {
        values.push(next.into());
        next += 1.0;
    }
    Layers(values)
}
