//! Single-pass map-only wire decoding for `Operation` without `serde_derive` sequence/reparse duplication.
use super::*;
use serde::Deserialize;

impl<'de> Deserialize<'de> for Operation {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OpVisitor;
        impl<'de> serde::de::Visitor<'de> for OpVisitor {
            type Value = Operation;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                otter_core::json_obj::expect_object(f)
            }
            #[inline(never)]
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                use otter_core::json_obj as jo;
                const ALL: &[&str] = &[
                    "operation",
                    "projectionId",
                    "sessionId",
                    "expectedDigest",
                    "objects",
                    "opId",
                    "baseModeRevision",
                    "mode",
                    "baseRevision",
                    "modeRevision",
                    "changes",
                    "expectedRevision",
                ];
                fn lookup(k: &str) -> Option<usize> {
                    match k {
                        "operation" => Some(0),
                        "projectionId" => Some(1),
                        "sessionId" => Some(2),
                        "expectedDigest" => Some(3),
                        "objects" => Some(4),
                        "opId" => Some(5),
                        "baseModeRevision" => Some(6),
                        "mode" => Some(7),
                        "baseRevision" => Some(8),
                        "modeRevision" => Some(9),
                        "changes" => Some(10),
                        "expectedRevision" => Some(11),
                        _ => None,
                    }
                }
                struct Slots {
                    operation: Option<String>,
                    projection_id: Option<String>,
                    session_id: Option<String>,
                    expected_digest: Option<String>,
                    objects: Option<Objects>,
                    op_id: Option<String>,
                    base_mode_revision: Option<u64>,
                    mode: Option<Mode>,
                    base_revision: Option<u64>,
                    mode_revision: Option<u64>,
                    changes: Option<Vec<Change>>,
                    expected_revision: Option<u64>,
                }
                let mut s = Slots {
                    operation: None,
                    projection_id: None,
                    session_id: None,
                    expected_digest: None,
                    objects: None,
                    op_id: None,
                    base_mode_revision: None,
                    mode: None,
                    base_revision: None,
                    mode_revision: None,
                    changes: None,
                    expected_revision: None,
                };
                let mut seen = 0u64;
                while let Some(idx) = jo::next_key_idx(&mut map, lookup, Some(ALL))? {
                    match idx {
                        0 => jo::set_field(&mut map, &mut s.operation, &mut seen, 0, "operation")?,
                        1 => jo::set_field(
                            &mut map,
                            &mut s.projection_id,
                            &mut seen,
                            1,
                            "projectionId",
                        )?,
                        2 => jo::set_field(&mut map, &mut s.session_id, &mut seen, 2, "sessionId")?,
                        3 => jo::set_field(
                            &mut map,
                            &mut s.expected_digest,
                            &mut seen,
                            3,
                            "expectedDigest",
                        )?,
                        4 => jo::set_field(&mut map, &mut s.objects, &mut seen, 4, "objects")?,
                        5 => jo::set_field(&mut map, &mut s.op_id, &mut seen, 5, "opId")?,
                        6 => jo::set_field(
                            &mut map,
                            &mut s.base_mode_revision,
                            &mut seen,
                            6,
                            "baseModeRevision",
                        )?,
                        7 => jo::set_field(&mut map, &mut s.mode, &mut seen, 7, "mode")?,
                        8 => jo::set_field(
                            &mut map,
                            &mut s.base_revision,
                            &mut seen,
                            8,
                            "baseRevision",
                        )?,
                        9 => jo::set_field(
                            &mut map,
                            &mut s.mode_revision,
                            &mut seen,
                            9,
                            "modeRevision",
                        )?,
                        10 => jo::set_field(&mut map, &mut s.changes, &mut seen, 10, "changes")?,
                        11 => jo::set_field(
                            &mut map,
                            &mut s.expected_revision,
                            &mut seen,
                            11,
                            "expectedRevision",
                        )?,
                        _ => unreachable!(),
                    }
                }
                let Some(op) = s.operation.as_deref() else {
                    return Err(jo::miss("operation"));
                };
                match op {
                    "read" => {
                        jo::check_variant_mask(
                            seen,
                            0b11,
                            0b11,
                            ALL,
                            &["operation", "projectionId"],
                        )?;
                        match s {
                            Slots {
                                projection_id: Some(projection_id),
                                ..
                            } => Ok(Operation::Read { projection_id }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "initialize" => {
                        jo::check_variant_mask(
                            seen,
                            0b1_1111,
                            0b1_1111,
                            ALL,
                            &[
                                "operation",
                                "projectionId",
                                "sessionId",
                                "expectedDigest",
                                "objects",
                            ],
                        )?;
                        match s {
                            Slots {
                                projection_id: Some(projection_id),
                                session_id: Some(session_id),
                                expected_digest: Some(expected_digest),
                                objects: Some(objects),
                                ..
                            } => Ok(Operation::Initialize {
                                projection_id,
                                session_id,
                                expected_digest,
                                objects,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "attach" => {
                        jo::check_variant_mask(
                            seen,
                            0b111,
                            0b111,
                            ALL,
                            &["operation", "projectionId", "sessionId"],
                        )?;
                        match s {
                            Slots {
                                projection_id: Some(projection_id),
                                session_id: Some(session_id),
                                ..
                            } => Ok(Operation::Attach {
                                projection_id,
                                session_id,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "mode" => {
                        let mask = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 5) | (1 << 6) | (1 << 7);
                        jo::check_variant_mask(
                            seen,
                            mask,
                            mask,
                            ALL,
                            &[
                                "operation",
                                "projectionId",
                                "sessionId",
                                "opId",
                                "baseModeRevision",
                                "mode",
                            ],
                        )?;
                        match s {
                            Slots {
                                projection_id: Some(projection_id),
                                session_id: Some(session_id),
                                op_id: Some(op_id),
                                base_mode_revision: Some(base_mode_revision),
                                mode: Some(mode),
                                ..
                            } => Ok(Operation::Mode {
                                projection_id,
                                session_id,
                                op_id,
                                base_mode_revision,
                                mode,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "apply" => {
                        let mask = (1 << 0)
                            | (1 << 1)
                            | (1 << 2)
                            | (1 << 5)
                            | (1 << 8)
                            | (1 << 9)
                            | (1 << 10);
                        jo::check_variant_mask(
                            seen,
                            mask,
                            mask,
                            ALL,
                            &[
                                "operation",
                                "projectionId",
                                "sessionId",
                                "opId",
                                "baseRevision",
                                "modeRevision",
                                "changes",
                            ],
                        )?;
                        match s {
                            Slots {
                                projection_id: Some(projection_id),
                                session_id: Some(session_id),
                                op_id: Some(op_id),
                                base_revision: Some(base_revision),
                                mode_revision: Some(mode_revision),
                                changes: Some(changes),
                                ..
                            } => Ok(Operation::Apply {
                                projection_id,
                                session_id,
                                op_id,
                                base_revision,
                                mode_revision,
                                changes,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "checkpoint" => {
                        let mask = (1 << 0) | (1 << 1) | (1 << 2) | (1 << 11);
                        jo::check_variant_mask(
                            seen,
                            mask,
                            mask,
                            ALL,
                            &["operation", "projectionId", "sessionId", "expectedRevision"],
                        )?;
                        match s {
                            Slots {
                                projection_id: Some(projection_id),
                                session_id: Some(session_id),
                                expected_revision: Some(expected_revision),
                                ..
                            } => Ok(Operation::Checkpoint {
                                projection_id,
                                session_id,
                                expected_revision,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    other => Err(jo::unknown_variant(
                        other,
                        &[
                            "read",
                            "initialize",
                            "attach",
                            "mode",
                            "apply",
                            "checkpoint",
                        ],
                    )),
                }
            }
        }
        deserializer.deserialize_map(OpVisitor)
    }
}
