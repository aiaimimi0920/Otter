//! Legacy ANGLE compatibility probes with a real test child; the product EXE rejects this retired entry.
use super::*;
use crate::{
    bounded_worker_process as process,
    shader_angle::{Texture, Uniform},
};
use std::{os::windows::io::OwnedHandle, path::PathBuf};
use windows::{core::w, Win32::System::LibraryLoader::GetModuleHandleW};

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
            suffix: " --exact shader_worker::tests::shader_worker_entry --ignored --nocapture",
            maximum: CHILD_LIMIT,
            pool: &CAPACITY,
            environment: process::Environment::SystemRoot,
        },
    )
}
fn execute(value: Invocation<'_>) -> (Result<Frame, Failure>, usize) {
    let mut probe = None;
    let result = client::run(
        value,
        Instant::now() + TIMEOUT,
        &|| false,
        |endpoint, deadline| {
            let child = spawn(endpoint, deadline)?;
            probe = Some(child.probe()?);
            Ok(child)
        },
    );
    let probe = probe.expect("real child was started");
    assert!(
        probe.exited(),
        "Shader API returned before child exit/reaping"
    );
    let peak = probe.peak_job_bytes().unwrap();
    assert!(peak > 0 && peak <= CHILD_LIMIT, "peak={peak}");
    drop(
        CAPACITY
            .reserve(CHILD_LIMIT)
            .expect("child capacity lease must be returned"),
    );
    assert_parent_has_no_angle();
    (result, peak)
}
fn assert_parent_has_no_angle() {
    for name in [w!("libEGL.dll"), w!("libGLESv2.dll")] {
        assert!(
            unsafe { GetModuleHandleW(name) }.is_err(),
            "parent must not load ANGLE"
        );
    }
}
#[test]
#[ignore = "requires explicit verified legacy ANGLE/browser fixtures"]
fn legacy_angle_child_matches_browser_contract_and_reaps() {
    let bundle = bundle();
    let cases = angle::contract_tests::cases();
    assert_parent_has_no_angle();
    for backend in [Backend::D3d11, Backend::Warp] {
        for case in &cases {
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
            let frame = result.unwrap();
            assert_eq!(frame.rgba.len(), case.expected_raw_rgba.len());
            let mut maximum = 0;
            for (index, (actual, expected)) in
                frame.rgba.iter().zip(&case.expected_raw_rgba).enumerate()
            {
                let delta = actual.abs_diff(*expected);
                let tolerance = u8::from(case.name == "loom-inverted-lut-tone" && index % 4 != 3);
                assert!(
                    delta <= tolerance,
                    "backend={backend:?} case={} byte={index}",
                    case.name
                );
                maximum = maximum.max(delta);
            }
            eprintln!("native-shader-child-contract: backend={backend:?} case={} max-byte-delta={maximum} peak-job-bytes={peak} reaped=true parent-angle=false", case.name);
        }
    }
}
#[test]
#[ignore = "requires explicit verified legacy ANGLE fixture; actual 4K allocation"]
fn legacy_angle_child_4k_identity_alpha_orientation_and_peak() {
    let bundle = bundle();
    let (width, height) = (3840u32, 2160u32);
    let mut pixels = vec![0; width as usize * height as usize * 4];
    for (index, pixel) in pixels.chunks_exact_mut(4).enumerate() {
        let x = index % width as usize;
        let y = index / width as usize;
        pixel.copy_from_slice(&[
            x as u8,
            y as u8,
            (x ^ y) as u8,
            [0, 64, 128, 255][index % 4],
        ]);
    }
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
        let start = Instant::now();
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
        eprintln!(
            "native-shader-child-4k-probe: backend={backend:?} peak-job-bytes={peak} success={}",
            result.is_ok()
        );
        let frame = result.unwrap();
        assert_eq!((frame.width, frame.height), (width, height));
        assert_eq!(frame.rgba.len(), pixels.len());
        // Report only the first differing byte; do not dump two private 4K images into test logs.
        let first = frame
            .rgba
            .iter()
            .zip(&pixels)
            .enumerate()
            .find(|(_, (actual, expected))| actual != expected)
            .map(|(index, (actual, expected))| (index, *actual, *expected));
        assert_eq!(first, None, "4K top-down raw RGBA including alpha=0 RGB");
        eprintln!("native-shader-child-4k: backend={backend:?} bytes={} peak-job-bytes={peak} elapsed-ms={} identity-alpha-orientation=true reaped=true", pixels.len(), start.elapsed().as_millis());
    }
}
#[test]
#[ignore = "requires explicit verified legacy ANGLE fixture"]
fn legacy_angle_child_compile_and_fingerprint_failures_are_typed_and_reaped() {
    let bundle = bundle();
    let mut wrong_identity = bundle.identity;
    wrong_identity.egl.sha256[0] ^= 1;
    let wrong = TrustedBundle::new(&bundle.directory, wrong_identity).unwrap();
    let pixels = [64, 32, 16, 128];
    let textures = [Texture {
        name: "input",
        width: 1,
        height: 1,
        rgba: &pixels,
    }];
    let request = || Request {
        vertex: angle::tests::VERTEX,
        fragment: "#version 300 es\nnot a shader",
        textures: &textures,
        uniforms: &[],
    };
    for (candidate, compile) in [(&bundle, true), (&wrong, false)] {
        let (result, peak) = execute(Invocation {
            bundle: candidate,
            backend: Backend::Warp,
            width: 1,
            height: 1,
            request: request(),
        });
        if compile {
            assert!(matches!(
                result,
                Err(Failure::Backend(angle::Error::Compile(_)))
            ));
        } else {
            assert!(matches!(
                result,
                Err(Failure::Backend(angle::Error::Library))
            ));
        }
        eprintln!("native-shader-child-failure: compile={compile} peak-job-bytes={peak} typed=true reaped=true");
    }
}

#[path = "shader_image_runtime_tests.rs"]
mod image;
