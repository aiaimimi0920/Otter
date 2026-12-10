//! Endpoint fixture regressions for admission, pausing, and bounded audio.
use super::*;
#[test]
fn silent_grant_never_opens_and_selected_device_failure_never_falls_back() {
    assert!(
        Input::with_device(Source::Silent, true, |_| panic!("silent direct activation"))
            .unwrap()
            .is_none()
    );
    assert_eq!(
        Input::with_device(Source::Microphone, true, |s| {
            assert_eq!(s, Source::Microphone);
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .err()
        .unwrap()
        .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert_eq!(
        Input::with_device(Source::Loopback, true, |s| {
            assert_eq!(s, Source::Loopback);
            Err(io::Error::from(io::ErrorKind::PermissionDenied))
        })
        .err()
        .unwrap()
        .kind(),
        io::ErrorKind::PermissionDenied
    );
    assert!(
        open_with(Source::default(), |_| panic!("silent activation"))
            .unwrap()
            .is_none()
    );
    for selected in [Source::Microphone, Source::Loopback] {
        let n = Cell::new(0);
        assert!(open_with(selected, |s| {
            assert_eq!(s, selected);
            n.set(n.get() + 1);
            Err(io::Error::other("synthetic denial"))
        })
        .is_err());
        assert_eq!(n.get(), 1);
    }
}
#[test]
fn paused_packet_tail_is_erased_and_cancel_drops_fake_device() {
    let t = tones();
    let at = |ms: u32, index: usize| {
        i16::from_le_bytes(
            t.slice(ms, ms + 1).unwrap()[index * 2..index * 2 + 2]
                .try_into()
                .unwrap(),
        )
    };
    assert_eq!((at(0, 18usize), at(100, 18usize)), (10_000, -10_000));
    assert_eq!((at(0, 0), at(100, 0)), (10_000, 10_000));
    assert!(t.slice(299, 301).is_err());
    let live = Rc::new(Cell::new(false));
    let stop = AtomicBool::new(false);
    let mut c = open_with(Source::Microphone, |s| {
        assert_eq!(s, Source::Microphone);
        synth(live.clone())
    })
    .unwrap()
    .unwrap();
    c.update(0, 0, true, &stop).unwrap();
    assert!(live.get());
    stop.store(true, Ordering::Release);
    assert!(c.update(5, 0, false, &stop).is_err());
    drop(c);
    assert!(!live.get());
}
#[test]
fn direct_loopback_pause_erases_straddling_tail_rejects_late_drift_and_device_failure_without_fallback(
) {
    use std::cell::RefCell;
    #[derive(Default)]
    struct Log {
        live: bool,
        dropped: bool,
        resets: u32,
        packets: Vec<(u64, Vec<u8>)>,
        fail_drain: Option<io::ErrorKind>,
    }
    struct Dev(Rc<RefCell<Log>>);
    impl Drop for Dev {
        fn drop(&mut self) {
            let mut l = self.0.borrow_mut();
            l.live = false;
            l.dropped = true;
        }
    }
    impl Device for Dev {
        fn start(&mut self) -> io::Result<()> {
            let mut l = self.0.borrow_mut();
            assert!(!l.live);
            l.live = true;
            Ok(())
        }
        fn stop(&mut self) -> io::Result<()> {
            let mut l = self.0.borrow_mut();
            assert!(l.live);
            l.live = false;
            Ok(())
        }
        fn reset(&mut self) -> io::Result<()> {
            let mut l = self.0.borrow_mut();
            assert!(!l.live);
            l.resets += 1;
            Ok(())
        }
        fn drain(
            &mut self,
            packet: &mut dyn FnMut(u64, &[u8]) -> io::Result<()>,
            _: &AtomicBool,
        ) -> io::Result<()> {
            let (fail, packets) = {
                let mut l = self.0.borrow_mut();
                (l.fail_drain.take(), std::mem::take(&mut l.packets))
            };
            if let Some(kind) = fail {
                return Err(io::Error::new(kind, "synthetic device invalidated"));
            }
            for (stamp, bytes) in packets {
                packet(stamp, &bytes)?;
            }
            Ok(())
        }
    }
    let stop = AtomicBool::new(false);
    let log = Rc::new(RefCell::new(Log::default()));
    let mut lb = streaming::Loopback::new(Box::new(Dev(log.clone()))).unwrap();
    lb.first_frame(0);
    lb.update(1_000_000, 0, true, &stop, |_| Ok(())).unwrap();
    let tail = 10_000i16.to_le_bytes().repeat(150 * 48);
    // Packet begins one QPC unit before the segment. Its first sample
    // is not authorized even though the offset is < one PCM period.
    let mut straddling = (-12_345i16).to_le_bytes().to_vec();
    straddling.extend(tail);
    log.borrow_mut().packets.push((999_999, straddling));
    let mut flushed = Vec::new();
    lb.update(2_000_000, 100, false, &stop, |pcm| {
        flushed.extend_from_slice(pcm);
        Ok(())
    })
    .unwrap();
    assert_eq!(flushed.len(), 100 * BYTES_MS);
    assert!(flushed
        .chunks_exact(2)
        .all(|b| i16::from_le_bytes([b[0], b[1]]) == 10_000));
    lb.update(8_000_000, 100, true, &stop, |_| Ok(())).unwrap();
    let mut resumed = Vec::new();
    lb.update(14_000_000, 700, false, &stop, |pcm| {
        resumed.extend_from_slice(pcm);
        Ok(())
    })
    .unwrap();
    assert_eq!(resumed.len(), 600 * BYTES_MS);
    assert!(
        resumed.iter().all(|&b| b == 0),
        "straddling pre-pause audio tail must be zeroed"
    );
    assert_eq!(log.borrow().resets, 2);

    // Late packet drifting behind the already-flushed base fails closed.
    lb.update(20_000_000, 700, true, &stop, |_| Ok(())).unwrap();
    lb.update(25_000_000, 1_200, true, &stop, |_| Ok(()))
        .unwrap();
    log.borrow_mut().packets.push((21_000_000, vec![0; 192]));
    assert!(lb
        .update(26_000_000, 1_300, true, &stop, |_| Ok(()))
        .is_err());

    // Window/backlog bound and mid-stream device failure fail closed without fallback.
    let calls = Cell::new(0);
    let fail_log = Rc::new(RefCell::new(Log::default()));
    let Some(Input::Direct(mut dev)) = Input::with_device(Source::Loopback, true, |s| {
        calls.set(calls.get() + 1);
        assert_eq!(s, Source::Loopback);
        Ok(Box::new(Dev(fail_log.clone())))
    })
    .unwrap() else {
        panic!("expected direct loopback");
    };
    assert_eq!(calls.get(), 1);
    dev.update(0, 0, true, &stop, |_| Ok(())).unwrap();
    assert!(dev
        .update(25_000_000, 2_500, true, &stop, |_| Ok(()))
        .is_err());
    fail_log.borrow_mut().fail_drain = Some(io::ErrorKind::BrokenPipe);
    assert_eq!(
        dev.update(100_000, 10, true, &stop, |_| Ok(()))
            .unwrap_err()
            .kind(),
        io::ErrorKind::BrokenPipe
    );
    assert_eq!(calls.get(), 1);
    drop(dev);
    assert!(fail_log.borrow().dropped);
}
