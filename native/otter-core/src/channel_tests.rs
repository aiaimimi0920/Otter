use super::*;
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

#[test]
fn ring_fifo_wraparound_and_backpressure() {
    let (tx, rx) = sync_channel::<u32>(3);
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
    tx.try_send(10).unwrap();
    tx.try_send(20).unwrap();
    tx.try_send(30).unwrap();
    assert_eq!(tx.try_send(40), Err(TrySendError::Full(40)));
    assert_eq!(rx.try_recv(), Ok(10));
    assert_eq!(rx.try_recv(), Ok(20));
    tx.try_send(40).unwrap();
    tx.try_send(50).unwrap();
    assert_eq!(tx.try_send(60), Err(TrySendError::Full(60)));
    assert_eq!(rx.recv(), Ok(30));
    assert_eq!(rx.recv(), Ok(40));
    assert_eq!(rx.recv(), Ok(50));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
}

#[test]
fn cloned_senders_and_drain_before_disconnect() {
    let (tx1, rx) = sync_channel::<u32>(2);
    let tx2 = tx1.clone();
    tx1.send(1).unwrap();
    drop(tx1);
    assert_eq!(rx.try_recv(), Ok(1));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
    tx2.send(2).unwrap();
    drop(tx2);
    assert_eq!(rx.try_recv(), Ok(2));
    assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    assert_eq!(rx.recv(), Err(RecvError));
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(5)),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn receiver_drop_wakes_blocked_sender_and_drops_buffered_items() {
    struct Track(u32, Arc<AtomicUsize>);
    impl Drop for Track {
        fn drop(&mut self) {
            self.1.fetch_add(self.0 as usize, Ordering::SeqCst);
        }
    }

    let dropped = Arc::new(AtomicUsize::new(0));
    let (tx, rx) = sync_channel::<Track>(1);
    tx.send(Track(7, Arc::clone(&dropped))).unwrap();
    let tx_bg = tx.clone();
    let dropped_bg = Arc::clone(&dropped);
    let handle = thread::spawn(move || tx_bg.send(Track(13, dropped_bg)));
    thread::sleep(Duration::from_millis(15));
    drop(rx);
    assert_eq!(dropped.load(Ordering::SeqCst), 7);
    let err = handle.join().unwrap().unwrap_err();
    assert_eq!(err.0 .0, 13);
    drop(err);
    assert_eq!(dropped.load(Ordering::SeqCst), 20);
    assert!(matches!(
        tx.try_send(Track(5, Arc::clone(&dropped))),
        Err(TrySendError::Disconnected(_))
    ));
    assert_eq!(dropped.load(Ordering::SeqCst), 25);
}

#[test]
fn recv_timeout_and_multithreaded_zst_and_values() {
    let (tx, rx) = sync_channel::<()>(1);
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(10)),
        Err(RecvTimeoutError::Timeout)
    );
    let tx_bg = tx.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(15));
        tx_bg.send(()).unwrap();
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(1)), Ok(()));
    t.join().unwrap();

    let (tx, rx) = sync_channel::<usize>(4);
    let p1 = tx.clone();
    let p2 = tx;
    let h1 = thread::spawn(move || {
        for i in 0..200 {
            p1.send(i * 2).unwrap();
        }
    });
    let h2 = thread::spawn(move || {
        for i in 0..200 {
            p2.send(i * 2 + 1).unwrap();
        }
    });
    let mut got = Vec::with_capacity(400);
    while let Ok(v) = rx.recv() {
        got.push(v);
    }
    h1.join().unwrap();
    h2.join().unwrap();
    got.sort_unstable();
    assert_eq!(got, (0..400).collect::<Vec<_>>());

    // Multi-producer contention stress on cap=1 and cap=4 verifies zero lost wakeups.
    for cap in [1usize, 4] {
        let (tx, rx) = sync_channel::<usize>(cap);
        let mut handles = Vec::new();
        for tid in 0..4 {
            let p = tx.clone();
            handles.push(thread::spawn(move || {
                for i in 0..500 {
                    p.send(tid * 500 + i).unwrap();
                }
            }));
        }
        drop(tx);
        let mut items = Vec::with_capacity(2000);
        while let Ok(v) = rx.recv() {
            items.push(v);
        }
        for h in handles {
            h.join().unwrap();
        }
        items.sort_unstable();
        assert_eq!(items, (0..2000).collect::<Vec<_>>());
    }
}
