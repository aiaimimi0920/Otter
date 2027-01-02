//! Synthetic authenticated mount + real renewal/TLS GET + installation through full application poll; no manual start/install.
use super::*;
use crate::{
    desktop::Apartment,
    device_session_client::tests::{
        accept, pairing::Files, reply, request, resolved_localhost_fixture as fixture_with_pem,
    },
};
use rustls::{ServerConnection, StreamOwned};
use sha2::{Digest, Sha256};
use std::os::windows::io::AsRawHandle;
#[path = "application_surface_attach_images_tests.rs"]
mod attach_images;
#[path = "application_surface_resources_fixture.rs"]
mod fixture;
#[path = "application_surface_forms_tests.rs"]
mod forms;
#[path = "application_surface_inline_tests.rs"]
mod inline;
#[path = "application_surface_javascript_tests.rs"]
mod javascript;
#[path = "application_surface_javascript_input_tests.rs"]
mod javascript_input;
#[path = "application_live_source_tests.rs"]
mod live_source;
#[path = "application_live_viewer_tests.rs"]
mod live_viewer;
#[path = "application_surface_real_loom_tests.rs"]
mod real_loom;

// Each Live peer is the sole acceptor on its own nonblocking loopback socket.
// Wait for incoming TLS connections, not one timer quantum per protocol step.
fn live_accept(listener: &std::net::TcpListener) -> crate::loom_bridge_stream::BridgeStream {
    use std::os::windows::io::AsRawSocket;
    use std::time::{Duration, Instant};
    use windows::Win32::Networking::WinSock::{WSAPoll, POLLRDNORM, SOCKET, WSAPOLLFD};
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut socket = WSAPOLLFD {
        fd: SOCKET(listener.as_raw_socket() as usize),
        events: POLLRDNORM,
        revents: Default::default(),
    };
    loop {
        match listener.accept() {
            Ok((tcp, _)) => {
                return crate::loom_bridge_stream::BridgeStream::new(tcp, deadline).unwrap()
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let ms = remaining.as_nanos().div_ceil(1_000_000) as i32;
                assert!(ms > 0, "Live TLS accept deadline");
                assert_eq!(
                    unsafe { WSAPoll(&mut socket, 1, ms) },
                    1,
                    "Live TLS listener"
                );
                assert!(socket.revents.contains(POLLRDNORM), "{:?}", socket.revents);
            }
            Err(e) => panic!("Live TLS accept: {e}"),
        }
    }
}

fn run(corrupt: bool, close_before_delivery: bool, encoding: Option<&str>) {
    let _com = Apartment::new().unwrap();
    let (files, store, _) = Files::new();
    let (listener, client, server, pem) = fixture_with_pem();
    // Client's origin is private; construct the identical canonical origin from the known listener port.
    let origin = format!(
        "https://localhost:{}",
        listener.local_addr().unwrap().port()
    );
    std::fs::write(files.root().join("fixture-ca.pem"), pem).unwrap();
    let bytes: Vec<[u8; 4]> = if corrupt || close_before_delivery {
        vec![[1, 2, 3, 255]]
    } else {
        vec![[1, 2, 3, 255], [4, 5, 6, 255]]
    };
    let bytes: Vec<Vec<u8>> = bytes
        .into_iter()
        .map(|color| {
            if encoding.is_none() {
                return color.to_vec();
            }
            let mut bytes = Vec::new();
            if encoding == Some("image/webp") {
                image_webp::WebPEncoder::new(&mut bytes)
                    .encode(&color, 1, 1, image_webp::ColorType::Rgba8)
                    .unwrap();
            } else {
                let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&color)
                    .unwrap();
            }
            bytes
        })
        .collect();
    let sizes: Vec<_> = bytes.iter().map(Vec::len).collect();
    let ids: Vec<String> = bytes
        .iter()
        .map(|b| format!("sha256:{:x}", Sha256::digest(b)))
        .collect();
    let expected = ids.clone();
    let peer = std::thread::spawn(move || {
        for index in 0..2 {
            let mut stream = StreamOwned::new(
                ServerConnection::new(server.clone()).unwrap(),
                accept(&listener),
            );
            let (head, _) = request(&mut stream);
            if index == 0 {
                assert!(head.starts_with("POST /v1/device-sessions/challenges "));
                reply(
                    &mut stream,
                    200,
                    br#"{"deviceId":"device-old","challengeId":"id","challenge":"value"}"#,
                );
            } else {
                assert!(head.starts_with("POST /v1/device-sessions "));
                reply(&mut stream,200,br#"{"deviceId":"device-old","token":"configured-token","expiresAtMs":18446744073709551615}"#);
            }
        }
        if !corrupt && !close_before_delivery {
            let mut stream = StreamOwned::new(
                ServerConnection::new(server.clone()).unwrap(),
                accept(&listener),
            );
            assert!(request(&mut stream).0.starts_with("GET /v1/live/sessions "));
            reply(
                &mut stream,
                200,
                br#"{"protocolVersion":"loom.live.v1","sessions":[]}"#,
            );
        }
        for (id, body) in expected.iter().zip(bytes) {
            let mut stream = StreamOwned::new(
                ServerConnection::new(server.clone()).unwrap(),
                accept(&listener),
            );
            let (head, _) = request(&mut stream);
            assert!(head.starts_with(&format!("GET /v1/surfaces/resources/{} ", &id[7..])));
            let lower = head.to_ascii_lowercase();
            assert!(lower.contains("authorization: device configured-token"));
            assert!(lower.contains("x-loom-surface-lease: lease:"));
            assert!(lower.contains("x-loom-device-nonce:"));
            reply(&mut stream, 200, if corrupt { b"bad!" } else { &body });
        }
        listener
    });
    unsafe {
        let mut app = fixture::application();
        app.authorization.borrow_mut().origin = Some(origin.clone());
        app.authorization_owner
            .start(crate::device_authorization_runtime::Task::Renew { client, store })
            .unwrap();
        {
            let handle = app.authorization_owner.wait_handles().next().unwrap();
            assert_eq!(
                windows::Win32::System::Threading::WaitForSingleObject(
                    HANDLE(handle.as_raw_handle()),
                    5000
                ),
                WAIT_OBJECT_0
            );
        }
        assert!(matches!(
            app.authorization_owner.poll().as_slice(),
            [crate::device_authorization_owner::Event::Authorized { .. }]
        ));
        let now = crate::desktop::surface_windows::now_ms().unwrap();
        let window = if let Some(mime) = encoding {
            fixture::window_images(&mut app, &origin, now, &ids, &sizes, mime)
        } else {
            fixture::window(&mut app, &origin, now, &ids)
        };
        app.surface_windows
            .insert(window)
            .unwrap_or_else(|_| panic!("window capacity"));
        if !corrupt && !close_before_delivery {
            let occupied: Vec<_> = (0..4)
                .map(|_| crate::live_relay_control_runtime::Slot::acquire().unwrap())
                .collect();
            app.poll_remote_live_with(false, |o| fixture::config(o, files.root()))
                .unwrap();
            assert_eq!(app.remote_sessions.wait_handles().count(), 0);
            drop(occupied); // WouldBlock did not consume the candidate; the first image can still start once capacity returns.
        }
        let _catalog_competitors = if !corrupt && !close_before_delivery {
            let occupied: Vec<_> = (0..3)
                .map(|_| crate::live_relay_control_runtime::Slot::acquire().unwrap())
                .collect();
            let lease = app.authorization_owner.lease(&origin, now).unwrap();
            app.remote_sessions
                .discover(fixture::config(&origin, files.root()).unwrap(), lease)
                .unwrap();
            fixture::wait(&app);
            // The completed catalog still holds the fourth slot. Full poll must reap the catalog before starting images;
            // otherwise images hit Busy, the catalog then consumes the last completion signal, and queued entries have no subsequent wakeup.
            occupied
        } else {
            Vec::new()
        };
        app.poll_remote_live_with(false, |o| fixture::config(o, files.root()))
            .unwrap();
        // The first turn starts one task only; completion handles then drive the next request without extra user messages.
        fixture::wait(&app);
        if close_before_delivery {
            app.surface_windows.close_all().unwrap();
        }
        if corrupt {
            assert!(app
                .poll_remote_live_with(false, |o| fixture::config(o, files.root()))
                .is_err());
        } else if close_before_delivery {
            // Verify only production resource cancellation/installation here; full lifecycle exit separately sends inactive HTTP.
            app.remote_sessions.cancel_surface_resources(|_, _| true);
            assert!(app.remote_sessions.poll_surfaces().is_empty());
            app.poll_surface_images_with(|o| fixture::config(o, files.root()))
                .unwrap();
        } else {
            app.poll_remote_live_with(false, |o| fixture::config(o, files.root()))
                .unwrap();
            assert_eq!(
                app.surface_windows
                    .iter_mut()
                    .next()
                    .unwrap()
                    .installed_images_for_test(),
                1
            );
            fixture::wait(&app);
            app.poll_remote_live_with(false, |o| fixture::config(o, files.root()))
                .unwrap();
        }
        let listener = peer.join().unwrap();
        for _ in 0..5 {
            if !close_before_delivery {
                app.poll_remote_live_with(false, |o| fixture::config(o, files.root()))
                    .unwrap();
            }
        }
        assert!(matches!(listener.accept(),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock));
        assert_eq!(app.remote_sessions.wait_handles().count(), 0);
        let window = app.surface_windows.iter_mut().next().unwrap();
        assert_eq!(
            window.installed_images_for_test(),
            if corrupt || close_before_delivery {
                0
            } else {
                2
            }
        );
        if !corrupt && !close_before_delivery {
            SendMessageW(window.edit_test_parent(), WM_PAINT, None, None);
            assert!(window.take_error().is_none());
            assert_eq!(window.uploaded_images_for_test(), 2);
        }
        // Do not fabricate remote deactivation ACK: this fixture owns only the resource GET server, so explicitly close local windows/authorization and drain.
        app.surface_windows.close_all().unwrap();
        app.authorization_owner.close();
        app.remote_sessions.close();
        assert!(app.remote_sessions.poll_surfaces().is_empty());
        assert!(app.remote_sessions.finished());
    }
}
#[test]
fn application_images_poll_fetches_installs_and_continues_on_completion_without_input() {
    run(false, false, None);
}
#[test]
fn application_images_failed_get_is_not_repeated_on_later_polls() {
    run(true, false, None);
}
#[test]
fn application_images_closed_window_discards_completed_get() {
    run(false, true, None);
}
#[test]
fn application_images_verified_resource_sniffs_png_despite_jpeg_mime() {
    run(false, false, Some("IMAGE/JPEG"));
}
#[test]
fn application_images_webp_resource_child_installs_and_paints() {
    run(false, false, Some("image/webp"));
}
