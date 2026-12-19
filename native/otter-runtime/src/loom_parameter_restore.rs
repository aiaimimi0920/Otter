//! Session-parameter initialization: retain public values undeclared by the current capability without turning them into editable declarations or connection ports.
use super::*;
impl Parameters {
    pub fn from_persisted(
        capability: &Capability<'_>,
        mut values: serde_json::Map<String, Value>,
    ) -> Result<Self, Error> {
        let mut candidate = Self::new(capability)?;
        let secret: Vec<_> = capability
            .parameters()
            .filter(|parameter| parameter.secret)
            .map(|parameter| parameter.id)
            .collect();
        values.retain(|id, _| !crate::graph_params::internal(id) && !secret.contains(&id.as_str()));
        // Validate borrowed candidates before moving them into the owner; unknown and declared fields share one byte/node/entry budget.
        validate(
            candidate
                .values
                .keys()
                .map(|id| (id.as_str(), values.get(id)))
                .chain(
                    values
                        .iter()
                        .filter(|(id, _)| !candidate.values.contains_key(*id))
                        .map(|(id, value)| (id.as_str(), Some(value))),
                ),
        )?;
        for (id, value) in &mut candidate.values {
            *value = values.remove(id);
        }
        candidate.retained = otter_core::btree::map(values);
        Ok(candidate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retained_values_survive_declared_edits_without_becoming_controls() {
        let definition = serde_json::json!({"id":"a","parameters":[{"id":"value","default":1},{"id":"secret","secret":true}]});
        let capability = Capability::new(&definition).unwrap();
        let values =
            serde_json::json!({"legacy":{"n":42},"secret":"hidden","__exec_mode":"ignore"})
                .as_object()
                .unwrap()
                .clone();
        let mut parameters = Parameters::from_persisted(&capability, values).unwrap();
        assert_eq!(parameters.get("value"), Some(None));
        assert!(parameters.get("legacy").is_none());
        assert!(parameters
            .entries()
            .any(|(id, value)| id == "legacy" && value == Some(&serde_json::json!({"n":42}))));
        assert!(!parameters
            .entries()
            .any(|(id, _)| id == "secret" || id == "__exec_mode"));
        parameters.set("value", Some(Value::from(2))).unwrap();
        assert_eq!(
            parameters.set("legacy", Some(Value::Null)),
            Err(Error::UnknownParameter)
        );
        let replacement = serde_json::json!({"legacy":false,"value":3})
            .as_object()
            .unwrap()
            .clone();
        parameters.replace(replacement).unwrap();
        assert!(parameters
            .entries()
            .any(|(id, value)| id == "legacy" && value == Some(&Value::Bool(false))));
        parameters.replace(serde_json::Map::new()).unwrap();
        assert!(!parameters.entries().any(|(id, _)| id == "legacy"));
    }
    #[test]
    fn retained_values_cannot_bypass_shared_budget() {
        let definition = serde_json::json!({"id":"a","parameters":[{"id":"value"}]});
        let capability = Capability::new(&definition).unwrap();
        let mut values = serde_json::Map::new();
        for key in ["legacy", "value"] {
            let value = Value::String("x".repeat(MAX_BYTES / 2));
            let separate = [(key.to_owned(), value.clone())].into_iter().collect();
            assert!(
                Parameters::from_persisted(&capability, separate).is_ok(),
                "{key} must fit by itself"
            );
            values.insert(key.to_owned(), value);
        }
        assert!(matches!(
            Parameters::from_persisted(&capability, values),
            Err(Error::Capacity)
        ));
    }
}
