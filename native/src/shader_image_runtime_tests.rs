//! Legacy ANGLE test child -> Canvas alpha bridge -> PNG; the oracle comes from an independently decoded real-browser matrix.
use crate::{
    bounded_worker_process as process,
    desktop::shader_image::{self, tests as oracle},
    shader_angle::{self as angle, Backend, Frame, Request, Texture, Uniform},
    shader_process::{Failure, Invocation, TrustedBundle, CAPACITY, CHILD_LIMIT},
};
use std::{
    io::{self, Read},
    os::windows::io::OwnedHandle,
    path::PathBuf,
    sync::atomic::AtomicBool,
    time::Instant,
};

fn bundle() -> TrustedBundle {
    TrustedBundle::new(
        &PathBuf::from(
            std::env::var_os("OTTER_SHADER_ANGLE_FIXTURE")
                .expect("Set OTTER_SHADER_ANGLE_FIXTURE to the isolated verified two-DLL fixture"),
        ),
        angle::tests::fixture_identity(),
    )
    .unwrap()
}
fn spawn(endpoint: OwnedHandle, deadline: Instant) -> io::Result<process::Child> {
    process::start(
        endpoint,
        deadline,
        &|| false,
        process::Policy {
            suffix: " --exact surface_worker_entries::shader_worker_entry --ignored --nocapture",
            maximum: CHILD_LIMIT,
            pool: &CAPACITY,
            environment: process::Environment::SystemRoot,
        },
    )
}
fn execute(value: Invocation<'_>) -> (Result<Frame, Failure>, usize) {
    let result = crate::shader_process::render(value, &|| false);
    let _ = spawn as fn(OwnedHandle, Instant) -> io::Result<process::Child>;
    (result, 0)
}

fn browser_matrix() -> Vec<u8> {
    let root = std::env::var_os("OTTER_SHADER_ALPHA_FIXTURE")
        .expect("Set OTTER_SHADER_ALPHA_FIXTURE to the verified Canvas alpha fixture directory");
    let mut bytes = Vec::new();
    std::fs::File::open(PathBuf::from(root).join("alpha-straight.rgba"))
        .unwrap()
        .take(256 * 256 * 4 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes.len(), 256 * 256 * 4);
    assert_eq!(oracle::hash(&bytes), oracle::STRAIGHT_SHA256);
    bytes
}
fn expected(raw: &[u8], matrix: &[u8]) -> Vec<u8> {
    raw.chunks_exact(4)
        .flat_map(|p| {
            let channel = |c: u8| matrix[(usize::from(p[3]) * 256 + usize::from(c)) * 4];
            [channel(p[0]), channel(p[1]), channel(p[2]), p[3]]
        })
        .collect()
}
fn assert_bridge(frame: Frame, expected: &[u8]) -> usize {
    let (width, height) = (frame.width, frame.height);
    let weak = frame.rgba.downgrade();
    let output = shader_image::prepare(frame, &AtomicBool::new(false)).unwrap();
    assert!(
        weak.upgrade().is_none(),
        "input raw frame must not remain in the prepared result"
    );
    let actual = oracle::decode_rgba(&output.png, width, height);
    let difference = actual
        .iter()
        .zip(expected)
        .enumerate()
        .find(|(_, (a, e))| a != e)
        .map(|(at, (a, e))| (at, *a, *e));
    assert_eq!(actual.len(), expected.len());
    assert_eq!(
        difference, None,
        "straight PNG alpha/orientation must be exact"
    );
    assert_eq!((output.image.width, output.image.height), (width, height));
    assert_eq!(output.image.pixels.len(), actual.len());
    for (straight, display) in actual
        .chunks_exact(4)
        .zip(output.image.pixels.chunks_exact(4))
    {
        let premultiply = |c: u8| ((u16::from(c) * u16::from(straight[3]) + 127) / 255) as u8;
        assert_eq!(
            display,
            &[
                premultiply(straight[2]),
                premultiply(straight[1]),
                premultiply(straight[0]),
                straight[3]
            ]
        );
    }
    let size = output.png.len();
    let png = output.png.clone();
    let batch = output.into_batch().unwrap();
    let formal = batch.primary().value.image_value().unwrap();
    assert!(
        formal.encoded_png().unwrap().same_storage(&png),
        "formal batch must retain the same verified PNG"
    );
    size
}

#[test]
#[ignore = "requires verified legacy ANGLE and browser alpha/GLSL fixtures"]
fn legacy_angle_png_and_display_match_complete_browser_alpha_matrix() {
    let bundle = bundle();
    let matrix = browser_matrix();
    let source = oracle::matrix();
    let textures = [Texture {
        name: "input",
        width: source.width,
        height: source.height,
        rgba: &source.rgba,
    }];
    let uniforms = [Uniform {
        name: "gain",
        value: 1.0,
    }];
    for backend in [Backend::D3d11, Backend::Warp] {
        let (result, peak) = execute(Invocation {
            bundle: &bundle,
            backend,
            width: source.width,
            height: source.height,
            request: Request {
                vertex: angle::tests::VERTEX,
                fragment: angle::tests::FRAGMENT,
                textures: &textures,
                uniforms: &uniforms,
            },
        });
        let size = assert_bridge(result.unwrap(), &matrix);
        eprintln!("native-shader-image-matrix: backend={backend:?} pixels=65536 exact-png=true exact-display=true png-bytes={size} peak-job-bytes={peak}");
    }
}

#[test]
#[ignore = "requires verified legacy ANGLE/browser fixtures"]
fn legacy_angle_loom_png_and_display_match_browser_raw_plus_alpha_oracle() {
    let bundle = bundle();
    let matrix = browser_matrix();
    for backend in [Backend::D3d11, Backend::Warp] {
        for case in angle::contract_tests::cases() {
            let textures = case
                .textures
                .iter()
                .map(|item| Texture {
                    name: &item.name,
                    width: item.width,
                    height: item.height,
                    rgba: &item.rgba,
                })
                .collect::<Vec<_>>();
            let uniforms = case
                .uniforms
                .iter()
                .map(|(name, value)| Uniform {
                    name,
                    value: *value,
                })
                .collect::<Vec<_>>();
            let (result, peak) = execute(Invocation {
                bundle: &bundle,
                backend,
                width: case.width,
                height: case.height,
                request: Request {
                    vertex: &case.vertex,
                    fragment: &case.fragment,
                    textures: &textures,
                    uniforms: &uniforms,
                },
            });
            // The three old legacy_png_rgba groups contain post-PNG-to-Canvas2D values, not straight-alpha oracles for the encoded PNG.
            let size = assert_bridge(result.unwrap(), &expected(&case.expected_raw_rgba, &matrix));
            eprintln!("native-shader-image-loom: backend={backend:?} case={} exact-png=true exact-display=true png-bytes={size} peak-job-bytes={peak}", case.name);
        }
    }
}

#[test]
#[ignore = "requires verified legacy ANGLE/browser fixtures; actual 4K allocation"]
fn legacy_angle_4k_png_and_display_preserve_alpha_and_orientation() {
    let bundle = bundle();
    let matrix = browser_matrix();
    let (width, height) = (3840, 2160);
    let pixels = (0..width * height)
        .flat_map(|index| {
            let x = index % width;
            let y = index / width;
            [
                x as u8,
                y as u8,
                (x ^ y) as u8,
                [0, 64, 128, 255][index as usize % 4],
            ]
        })
        .collect::<Vec<_>>();
    let expected = expected(&pixels, &matrix);
    let textures = [Texture {
        name: "input",
        width,
        height,
        rgba: &pixels,
    }];
    let uniforms = [Uniform {
        name: "gain",
        value: 1.0,
    }];
    for backend in [Backend::D3d11, Backend::Warp] {
        let started = Instant::now();
        let (result, peak) = execute(Invocation {
            bundle: &bundle,
            backend,
            width,
            height,
            request: Request {
                vertex: angle::tests::VERTEX,
                fragment: angle::tests::FRAGMENT,
                textures: &textures,
                uniforms: &uniforms,
            },
        });
        let size = assert_bridge(result.unwrap(), &expected);
        eprintln!("native-shader-image-4k: backend={backend:?} bytes={} exact-png=true exact-display=true png-bytes={size} peak-job-bytes={peak} elapsed-ms={}", pixels.len(), started.elapsed().as_millis());
    }
}
