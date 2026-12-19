//! Single-pass map-only wire decoding for Canvas `Segment` and `Draw` commands without `serde_derive` duplication.
use super::{Draw, Segment, State};
use serde::Deserialize;

impl<'de> Deserialize<'de> for Segment {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SegVisitor;
        impl<'de> serde::de::Visitor<'de> for SegVisitor {
            type Value = Segment;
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
                    "kind", "point", "points", "center", "radius", "start", "end", "ccw",
                ];
                fn lookup(k: &str) -> Option<usize> {
                    match k {
                        "kind" => Some(0),
                        "point" => Some(1),
                        "points" => Some(2),
                        "center" => Some(3),
                        "radius" => Some(4),
                        "start" => Some(5),
                        "end" => Some(6),
                        "ccw" => Some(7),
                        _ => None,
                    }
                }
                struct Slots {
                    kind: Option<String>,
                    point: Option<[f32; 2]>,
                    points: Option<[[f32; 2]; 3]>,
                    center: Option<[f32; 2]>,
                    radius: Option<f32>,
                    start: Option<f32>,
                    end: Option<f32>,
                    ccw: Option<bool>,
                }
                let mut s = Slots {
                    kind: None,
                    point: None,
                    points: None,
                    center: None,
                    radius: None,
                    start: None,
                    end: None,
                    ccw: None,
                };
                let mut seen = 0u64;
                while let Some(idx) = jo::next_key_idx(&mut map, lookup, Some(ALL))? {
                    match idx {
                        0 => jo::set_field(&mut map, &mut s.kind, &mut seen, 0, "kind")?,
                        1 => jo::set_field(&mut map, &mut s.point, &mut seen, 1, "point")?,
                        2 => jo::set_field(&mut map, &mut s.points, &mut seen, 2, "points")?,
                        3 => jo::set_field(&mut map, &mut s.center, &mut seen, 3, "center")?,
                        4 => jo::set_field(&mut map, &mut s.radius, &mut seen, 4, "radius")?,
                        5 => jo::set_field(&mut map, &mut s.start, &mut seen, 5, "start")?,
                        6 => jo::set_field(&mut map, &mut s.end, &mut seen, 6, "end")?,
                        7 => jo::set_field(&mut map, &mut s.ccw, &mut seen, 7, "ccw")?,
                        _ => unreachable!(),
                    }
                }
                let Some(kind) = s.kind.as_deref() else {
                    return Err(jo::miss("kind"));
                };
                match kind {
                    "move" => {
                        let m = 1 | (1 << 1);
                        jo::check_variant_mask(seen, m, m, ALL, &["kind", "point"])?;
                        match s {
                            Slots {
                                point: Some(point), ..
                            } => Ok(Segment::Move { point }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "line" => {
                        let m = 1 | (1 << 1);
                        jo::check_variant_mask(seen, m, m, ALL, &["kind", "point"])?;
                        match s {
                            Slots {
                                point: Some(point), ..
                            } => Ok(Segment::Line { point }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "curve" => {
                        let m = 1 | (1 << 2);
                        jo::check_variant_mask(seen, m, m, ALL, &["kind", "points"])?;
                        match s {
                            Slots {
                                points: Some(points),
                                ..
                            } => Ok(Segment::Curve { points }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "arc" => {
                        let m = 1 | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6) | (1 << 7);
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &["kind", "center", "radius", "start", "end", "ccw"],
                        )?;
                        match s {
                            Slots {
                                center: Some(center),
                                radius: Some(radius),
                                start: Some(start),
                                end: Some(end),
                                ccw: Some(ccw),
                                ..
                            } => Ok(Segment::Arc {
                                center,
                                radius,
                                start,
                                end,
                                ccw,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "close" => {
                        jo::check_variant_mask(seen, 1, 1, ALL, &["kind"])?;
                        Ok(Segment::Close)
                    }
                    other => Err(jo::unknown_variant(
                        other,
                        &["move", "line", "curve", "arc", "close"],
                    )),
                }
            }
        }
        deserializer.deserialize_map(SegVisitor)
    }
}

impl<'de> Deserialize<'de> for Draw {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct DrawVisitor;
        impl<'de> serde::de::Visitor<'de> for DrawVisitor {
            type Value = Draw;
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
                    "kind",
                    "id",
                    "source",
                    "destination",
                    "transform",
                    "alpha",
                    "smooth",
                    "rect",
                    "state",
                    "stroke",
                    "path",
                    "evenodd",
                    "text",
                    "point",
                ];
                fn lookup(k: &str) -> Option<usize> {
                    match k {
                        "kind" => Some(0),
                        "id" => Some(1),
                        "source" => Some(2),
                        "destination" => Some(3),
                        "transform" => Some(4),
                        "alpha" => Some(5),
                        "smooth" => Some(6),
                        "rect" => Some(7),
                        "state" => Some(8),
                        "stroke" => Some(9),
                        "path" => Some(10),
                        "evenodd" => Some(11),
                        "text" => Some(12),
                        "point" => Some(13),
                        _ => None,
                    }
                }
                struct Slots {
                    kind: Option<String>,
                    id: Option<String>,
                    source: Option<[f32; 4]>,
                    destination: Option<[f32; 4]>,
                    transform: Option<[f32; 6]>,
                    alpha: Option<f32>,
                    smooth: Option<bool>,
                    rect: Option<[f32; 4]>,
                    state: Option<State>,
                    stroke: Option<bool>,
                    path: Option<Vec<Segment>>,
                    evenodd: Option<bool>,
                    text: Option<String>,
                    point: Option<[f32; 2]>,
                }
                let mut s = Slots {
                    kind: None,
                    id: None,
                    source: None,
                    destination: None,
                    transform: None,
                    alpha: None,
                    smooth: None,
                    rect: None,
                    state: None,
                    stroke: None,
                    path: None,
                    evenodd: None,
                    text: None,
                    point: None,
                };
                let mut seen = 0u64;
                while let Some(idx) = jo::next_key_idx(&mut map, lookup, Some(ALL))? {
                    match idx {
                        0 => jo::set_field(&mut map, &mut s.kind, &mut seen, 0, "kind")?,
                        1 => jo::set_field(&mut map, &mut s.id, &mut seen, 1, "id")?,
                        2 => jo::set_field(&mut map, &mut s.source, &mut seen, 2, "source")?,
                        3 => jo::set_field(
                            &mut map,
                            &mut s.destination,
                            &mut seen,
                            3,
                            "destination",
                        )?,
                        4 => jo::set_field(&mut map, &mut s.transform, &mut seen, 4, "transform")?,
                        5 => jo::set_field(&mut map, &mut s.alpha, &mut seen, 5, "alpha")?,
                        6 => jo::set_field(&mut map, &mut s.smooth, &mut seen, 6, "smooth")?,
                        7 => jo::set_field(&mut map, &mut s.rect, &mut seen, 7, "rect")?,
                        8 => jo::set_field(&mut map, &mut s.state, &mut seen, 8, "state")?,
                        9 => jo::set_field(&mut map, &mut s.stroke, &mut seen, 9, "stroke")?,
                        10 => jo::set_field(&mut map, &mut s.path, &mut seen, 10, "path")?,
                        11 => jo::set_field(&mut map, &mut s.evenodd, &mut seen, 11, "evenodd")?,
                        12 => jo::set_field(&mut map, &mut s.text, &mut seen, 12, "text")?,
                        13 => jo::set_field(&mut map, &mut s.point, &mut seen, 13, "point")?,
                        _ => unreachable!(),
                    }
                }
                let Some(kind) = s.kind.as_deref() else {
                    return Err(jo::miss("kind"));
                };
                match kind {
                    "image" => {
                        let m = 0b111_1111;
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &[
                                "kind",
                                "id",
                                "source",
                                "destination",
                                "transform",
                                "alpha",
                                "smooth",
                            ],
                        )?;
                        match s {
                            Slots {
                                id: Some(id),
                                source: Some(source),
                                destination: Some(destination),
                                transform: Some(transform),
                                alpha: Some(alpha),
                                smooth: Some(smooth),
                                ..
                            } => Ok(Draw::Image {
                                id,
                                source,
                                destination,
                                transform,
                                alpha,
                                smooth,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "clear" => {
                        let m = 1 | (1 << 7) | (1 << 4);
                        jo::check_variant_mask(seen, m, m, ALL, &["kind", "rect", "transform"])?;
                        match s {
                            Slots {
                                rect: Some(rect),
                                transform: Some(transform),
                                ..
                            } => Ok(Draw::Clear { rect, transform }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "rect" => {
                        let m = 1 | (1 << 7) | (1 << 8) | (1 << 9);
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &["kind", "rect", "state", "stroke"],
                        )?;
                        match s {
                            Slots {
                                rect: Some(rect),
                                state: Some(state),
                                stroke: Some(stroke),
                                ..
                            } => Ok(Draw::Rect {
                                rect,
                                state,
                                stroke,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "path" => {
                        let m = 1 | (1 << 10) | (1 << 8) | (1 << 9) | (1 << 11);
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &["kind", "path", "state", "stroke", "evenodd"],
                        )?;
                        match s {
                            Slots {
                                path: Some(path),
                                state: Some(state),
                                stroke: Some(stroke),
                                evenodd: Some(evenodd),
                                ..
                            } => Ok(Draw::Path {
                                path,
                                state,
                                stroke,
                                evenodd,
                            }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    "text" => {
                        let m = 1 | (1 << 12) | (1 << 13) | (1 << 8);
                        jo::check_variant_mask(
                            seen,
                            m,
                            m,
                            ALL,
                            &["kind", "text", "point", "state"],
                        )?;
                        match s {
                            Slots {
                                text: Some(text),
                                point: Some(point),
                                state: Some(state),
                                ..
                            } => Ok(Draw::Text { text, point, state }),
                            _ => Err(jo::miss("")),
                        }
                    }
                    other => Err(jo::unknown_variant(
                        other,
                        &["image", "clear", "rect", "path", "text"],
                    )),
                }
            }
        }
        deserializer.deserialize_map(DrawVisitor)
    }
}
