//! Interruptible deadlines for the optional presenter (LLP 1197 D1).
#[path = "../src/win32/alarm.rs"]
mod alarm;
use std::time::Duration;

#[test]
fn seeded_early_or_absolute_due_time() {
    for (nanos, expected) in [(0, -1), (1, -1), (100, -1), (101, -2), (8_000_001, -80_001)] {
        let due = alarm::relative(Duration::from_nanos(nanos));
        assert_eq!(due, expected);
        // An absolute wait goes into the past. Truncation can fire early.
        assert_ne!(due, due.abs());
        if nanos % 100 != 0 {
            assert_ne!(due, -(nanos as i64 / 100));
        }
    }
    assert_eq!(alarm::relative(Duration::MAX), -i64::MAX);
}

#[cfg(windows)]
#[test]
fn seeded_missing_input_or_stale_signal() {
    use std::sync::mpsc::RecvTimeoutError::{Disconnected, Timeout};
    let (tx, rx) = alarm::channel(2);
    tx.try_send(1).unwrap();
    assert_eq!(rx.recv_timeout(Duration::ZERO), Ok(1));
    assert_eq!(rx.recv_timeout(Duration::from_millis(2)), Err(Timeout));
    // Older systems may have declined a high-resolution handle.
    let precise = rx.precise();
    let (independent, idle) = alarm::channel(1);
    independent.try_send(4).unwrap();
    assert_eq!(
        independent.try_send(5),
        Err(std::sync::mpsc::TrySendError::Full(5))
    );
    assert_eq!(idle.try_recv(), Ok(4));
    assert_eq!(idle.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty));
    assert!(!idle.precise());
    let other = tx.clone();
    let worker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(25));
        other.try_send(2).unwrap();
        other.try_send(3).unwrap();
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(2));
    assert_eq!(rx.recv().unwrap(), 3);
    worker.join().unwrap();
    assert_eq!(rx.recv_timeout(Duration::from_millis(3)), Err(Timeout));
    let closer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(15));
        drop(tx);
    });
    assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Err(Disconnected));
    closer.join().unwrap();
    assert_eq!(rx.precise(), precise);
}
