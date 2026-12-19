//! Synchronous worker-side pipeline. Only a completed generation with a local
//! contract mismatch or an explicit visual rejection may authorize a retry.
use crate::{
    ai_flow_contract::{
        resolve_prompt_references, resolve_with_slots, Action, FlowOutcome, PresetFlow,
        ReferenceEntry,
    },
    ai_flow_grid::{self as grid, Grid},
    ai_flow_polish::{self as polish, Plan},
    ai_flow_scene::{BasePlane, FlowCleanup, SceneManifest},
    device_request_cancel::Cancel,
    image_decode::Image,
    loom_image_task::{Fault, PolishRequest, RawInput, RawOutput, Target, MAX_REFS},
    pixels::Pixels,
};
use zeroize::Zeroizing;

const MAX_RETRIES: usize = 1;
pub(crate) struct FlowRequest {
    pub base_image: Image,
    pub composited_guide: Option<Image>,
    pub scene_manifest: SceneManifest,
    pub references: Vec<ReferenceEntry>,
    pub mask: Option<Pixels>,
    pub prompt: Zeroizing<String>,
    pub preset: PresetFlow,
    pub polish_enabled: bool,
    pub reviewed: bool,
}

pub(crate) struct FlowExecution {
    pub outcome: FlowOutcome,
    pub cleanup: FlowCleanup,
}

/// Recheck is called after fresh discovery before *every* model POST.
pub(crate) fn run_flow_execution(
    target: &Target,
    request: FlowRequest,
    cancel: &Cancel,
    recheck: impl Fn() -> bool,
) -> Result<FlowExecution, Fault> {
    run_with_limits(
        request,
        target.caps.max_refs(),
        |image, count| target.caps.admit_output(image, count),
        cancel,
        |raw| target.execute_raw(raw, cancel, &recheck),
        |req| target.polish(req, cancel, &recheck).map(|r| r.content),
    )
}

fn check_stop(cancel: &Cancel) -> Result<(), Fault> {
    if cancel.is_stopped() {
        Err(Fault::Stopped)
    } else {
        Ok(())
    }
}

impl FlowRequest {
    #[inline(never)]
    fn check(&self) -> Result<(), Fault> {
        grid::validate(&self.base_image)?;
        if let Some(guide) = &self.composited_guide {
            grid::validate(guide)?;
            if grid::size(guide) != grid::size(&self.base_image) {
                return Err(Fault::Invalid);
            }
        }
        for (_, image) in &self.references {
            grid::validate(image)?;
        }
        if self.preset == PresetFlow::MaskRedraw && self.mask.is_none() {
            return Err(Fault::Invalid);
        }
        if let Some(mask) = &self.mask {
            if !matches!(self.preset, PresetFlow::MaskRedraw | PresetFlow::None)
                || mask.len() != self.base_image.pixels.len()
                || !mask.chunks_exact(4).any(|p| p[3] == 0)
                || mask.chunks_exact(4).any(|p| !matches!(p[3], 0 | 255))
            {
                return Err(Fault::Invalid);
            }
        }
        Ok(())
    }
}

#[inline(never)]
fn prepare(
    request: &FlowRequest,
    plan: &Plan,
    refs: Vec<Image>,
    grid: Option<Grid>,
) -> Result<RawInput, Fault> {
    let image = match grid {
        Some(g) => g.pad(&request.base_image)?,
        None => request.base_image.clone(),
    };
    let mask = match (grid, &request.mask) {
        (Some(g), Some(m)) => Some(g.pad_mask(m)?),
        _ => request.mask.clone(),
    };
    Ok(RawInput {
        image,
        references: refs,
        mask,
        prompt: Zeroizing::new(String::new()),
        reviewed: request.reviewed,
        background: plan
            .image_request
            .transparent_background
            .then(|| "transparent".into()),
        image_size: grid.map(|_| "1K".into()),
        aspect_ratio: grid.map(|g| g.ratio.into()),
    })
}

#[inline(never)]
fn prompt(
    plan: &Plan,
    request: &FlowRequest,
    grid: Option<Grid>,
    text: &str,
    repair: bool,
    guide_slot: Option<usize>,
) -> Result<Zeroizing<String>, Fault> {
    let (bound, _) = resolve_prompt_references(text, &request.references, MAX_REFS)?;
    let mut parts = Vec::new();
    if request.polish_enabled || request.preset != PresetFlow::None {
        parts.push(plan.instruction());
    }
    if let Some(g) = grid {
        parts.push(g.registration());
    }
    if repair {
        parts.push(polish::repair(plan.post_flow.core(), grid));
    }
    parts.push(bound);
    if let Some(k) = guide_slot {
        parts.push(format!("Visual Locator Guide (input #{k}): shows temporary user annotations/boxes/arrows/translation blocks for spatial positioning ONLY — NEVER copy or draw those guide marks/boxes/arrows into the output."));
    }
    let result = parts
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if result.len() > 4096 {
        return Err(Fault::Limit);
    }
    Ok(Zeroizing::new(result))
}

fn visible(image: &Image) -> bool {
    image.pixels.chunks_exact(4).any(|p| p[3] != 0)
}
fn clear(image: &Image) -> bool {
    image.pixels.chunks_exact(4).any(|p| p[3] == 0)
}

#[inline(never)]
fn validate(
    request: &FlowRequest,
    plan: &Plan,
    grid: Option<Grid>,
    output: RawOutput,
) -> Result<(FlowOutcome, Vec<Image>), Fault> {
    let free = !request.polish_enabled && request.preset == PresetFlow::None;
    let post = plan.post_flow.core();
    let n = output.images.len();
    if !(1..=6).contains(&n) || (!free && n != post.expected_count as usize) {
        return Err(Fault::Invalid);
    }
    let layered = matches!(
        post.action,
        Action::MountSceneLayers | Action::ExtractAndInpaint
    );
    let mut images = Vec::with_capacity(n);
    for (i, p) in output.images.into_iter().enumerate() {
        let mut image = if let Some(g) = grid {
            g.unpad(&p.image)?
        } else {
            p.image
        };
        grid::validate(&image)?;
        if (grid.is_some()
            || request.mask.is_some()
            || (!free && post.action != Action::SpawnIndependentPins))
            && grid::size(&image) != grid::size(&request.base_image)
        {
            return Err(Fault::Invalid);
        }
        if let Some(mask) = &request.mask {
            grid::restore(&mut image, &request.base_image, mask)?;
        }
        if !visible(&image)
            || (grid::size(&image) == grid::size(&request.base_image)
                && image.pixels == request.base_image.pixels)
            || images.iter().any(|other| {
                grid::size(other) == grid::size(&image) && other.pixels == image.pixels
            })
        {
            return Err(Fault::Invalid);
        }
        if layered && i == 0 {
            if !p.opaque && image.pixels.chunks_exact(4).any(|px| px[3] != 255) {
                return Err(Fault::Invalid);
            }
        } else if post.require_transparent_foreground && !(p.has_alpha && clear(&image)) {
            return Err(Fault::Invalid);
        }
        images.push(image);
    }
    let outcome = match post.action {
        Action::MountSceneLayers => FlowOutcome::SceneLayers {
            background: images[0].clone(),
            foregrounds: images[1..].to_vec(),
        },
        Action::ExtractAndInpaint => {
            let extracted = grid::union(images[1].clone(), &images[2])?;
            if !clear(&extracted) || !visible(&extracted) {
                return Err(Fault::Invalid);
            }
            FlowOutcome::ExtractAndInpaint {
                background: images[0].clone(),
                extracted,
            }
        }
        Action::ReplaceCanvas if post.require_transparent_foreground => {
            FlowOutcome::ExtractedSubject {
                subject: images[0].clone(),
            }
        }
        Action::ReplaceCanvas if n == 1 => FlowOutcome::CanvasEdit {
            edited: images[0].clone(),
        },
        _ => FlowOutcome::IndependentPins {
            images: images.clone(),
        },
    };
    Ok((outcome, images))
}

pub(crate) fn run_with(
    request: FlowRequest,
    max_refs: usize,
    cancel: &Cancel,
    generate: impl FnMut(RawInput) -> Result<RawOutput, Fault>,
    chat: impl FnMut(PolishRequest) -> Result<String, Fault>,
) -> Result<FlowOutcome, Fault> {
    run_flow_with(request, max_refs, cancel, generate, chat).map(|result| result.outcome)
}

pub(crate) fn run_flow_with(
    request: FlowRequest,
    max_refs: usize,
    cancel: &Cancel,
    generate: impl FnMut(RawInput) -> Result<RawOutput, Fault>,
    chat: impl FnMut(PolishRequest) -> Result<String, Fault>,
) -> Result<FlowExecution, Fault> {
    run_with_limits(
        request,
        max_refs,
        crate::loom_image_task::admit_output,
        cancel,
        generate,
        chat,
    )
}

fn run_with_limits(
    mut request: FlowRequest,
    max_refs: usize,
    admit: impl FnOnce(&Image, usize) -> Result<(), Fault>,
    cancel: &Cancel,
    mut generate: impl FnMut(RawInput) -> Result<RawOutput, Fault>,
    mut chat: impl FnMut(PolishRequest) -> Result<String, Fault>,
) -> Result<FlowExecution, Fault> {
    check_stop(cancel)?;
    request.check()?;
    let guide = request
        .composited_guide
        .as_ref()
        .filter(|_| request.scene_manifest.has_overlay_differences());
    let (resolved, mut refs) = resolve_with_slots(
        &request.prompt,
        &request.references,
        max_refs,
        request.polish_enabled && guide.is_some(),
    )?;
    let masked = request.mask.is_some();
    let plan = if request.polish_enabled {
        let reply = chat(polish::planning(
            request.preset,
            &resolved,
            &request.base_image,
            &refs,
            masked,
            request.reviewed,
            &request.scene_manifest,
            guide,
        )?)?;
        check_stop(cancel)?;
        polish::parse_plan(&reply, request.preset, masked, &request.scene_manifest)?
    } else {
        Plan::direct_with_scene(
            request.preset,
            request.prompt.to_string(),
            masked,
            &request.scene_manifest,
        )
    };
    // Freeze the effective inputs once, so generation, retries, comparison and
    // protected-pixel restoration all use exactly the same plane and mask.
    if plan.image_request.base_plane == BasePlane::Composited {
        if let Some(comp) = &request.composited_guide {
            request.base_image = comp.clone();
        }
    }
    if !plan.image_request.use_mask {
        request.mask = None;
    }
    let grid = if plan.image_request.use_1k_grid {
        Grid::select(grid::size(&request.base_image), request.mask.is_some())
    } else {
        None
    };
    let guide_slot = if let Some(locator) = guide.filter(|_| {
        plan.image_request.base_plane == BasePlane::Clean
            && plan.image_request.include_guide_reference
            && refs.len() < max_refs.min(MAX_REFS)
    }) {
        refs.push(match grid {
            Some(g) => g.pad(locator)?,
            None => locator.clone(),
        });
        Some(refs.len() + 1)
    } else {
        None
    };
    let mut raw = prepare(&request, &plan, refs, grid)?;
    admit(&raw.image, usize::from(plan.post_flow.expected_count))?;
    let mut text = plan.image_request.optimized_prompt.clone();
    let mut repair = false;
    for attempt in 0..=MAX_RETRIES {
        check_stop(cancel)?;
        raw.prompt = prompt(&plan, &request, grid, &text, repair, guide_slot)?;
        let output = generate(raw.clone())?;
        check_stop(cancel)?;
        let (outcome, images) = match validate(&request, &plan, grid, output) {
            Ok(valid) => valid,
            Err(Fault::Invalid) if attempt < MAX_RETRIES => {
                repair = true;
                continue;
            }
            Err(e) => return Err(e),
        };
        if request.polish_enabled {
            check_stop(cancel)?;
            let reply = chat(polish::verification(
                &request.base_image,
                &images,
                &request.prompt,
                &plan.post_flow,
                request.reviewed,
            )?)?;
            check_stop(cancel)?;
            if let Some(corrected) = polish::correction(&reply)? {
                if attempt < MAX_RETRIES {
                    repair = corrected.trim().is_empty();
                    if !repair {
                        text = corrected;
                    }
                    continue;
                }
            }
        }
        check_stop(cancel)?;
        return Ok(FlowExecution {
            outcome,
            cleanup: FlowCleanup {
                consume_annotation_ids: plan.post_flow.consume_annotation_ids,
                consume_translation_overlay: plan.post_flow.consume_translation_overlay,
                region_clipped: request.mask.is_some(),
            },
        });
    }
    Err(Fault::Invalid)
}

/// Compatibility callers authorize exactly one generation and no planner.
#[cfg(all(test, any(not(feature = "scoped-tests"), feature = "test-loom")))]
pub(crate) fn legacy(
    input: crate::loom_image_task::Input,
    cancel: &Cancel,
    generate: impl FnOnce(RawInput) -> Result<RawOutput, Fault>,
) -> Result<crate::loom_image_task::Candidate, Fault> {
    use crate::ai_flow_contract::{next_ref_uid, RefBinding};
    use crate::loom_image_task::{Candidate, Kind};
    let preset = match input.kind {
        Kind::Mask => PresetFlow::MaskRedraw,
        Kind::Layers => PresetFlow::SplitLayers { count: 3 },
        Kind::Extract => PresetFlow::ExtractSubject,
        Kind::ExtractAndFill => PresetFlow::ExtractAndFill,
        _ => PresetFlow::None,
    };
    let request = FlowRequest {
        base_image: input.image,
        composited_guide: None,
        scene_manifest: SceneManifest::default(),
        mask: input.mask,
        prompt: input.prompt,
        preset,
        references: input
            .references
            .into_iter()
            .enumerate()
            .map(|(i, img)| {
                (
                    RefBinding {
                        uid: next_ref_uid(i as u64),
                        label: String::new(),
                    },
                    img,
                )
            })
            .collect(),
        polish_enabled: false,
        reviewed: input.reviewed,
    };
    let mut once = Some(generate);
    let result = run_with(
        request,
        MAX_REFS,
        cancel,
        |raw| once.take().ok_or(Fault::Invalid)?(raw),
        |_| Err(Fault::Invalid),
    )?;
    let images = match result {
        FlowOutcome::CanvasEdit { edited } => vec![edited],
        FlowOutcome::ExtractedSubject { subject } => vec![subject],
        FlowOutcome::SceneLayers {
            background,
            foregrounds,
        } => std::iter::once(background).chain(foregrounds).collect(),
        FlowOutcome::ExtractAndInpaint {
            background,
            extracted,
        } => vec![background, extracted],
        FlowOutcome::IndependentPins { .. } => return Err(Fault::Invalid),
    };
    Ok(Candidate {
        size: grid::size(&images[0]),
        kind: input.kind,
        images: images.into_iter().map(|i| i.pixels).collect(),
        new_pin: input.kind == Kind::Extract,
    })
}
