//! Give an armed session a precise one-shot wait without changing clock resolution.
pub(super) fn relative(wait: std::time::Duration) -> i64 {
    // Negative means relative. Round up to the next hundred nanoseconds.
    -(wait.as_nanos().div_ceil(100).clamp(1, i64::MAX as u128) as i64)
}

#[cfg(windows)]
pub(super) use native::*;
#[cfg(windows)]
mod native {
    use std::{
        os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
        ptr::null,
        sync::{mpsc, Arc, OnceLock},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::{Foundation::*, System::Threading::*};

    type Signal = Arc<OnceLock<Option<OwnedHandle>>>;
    pub type Sender<T> = Arc<Post<T>>;
    pub struct Post<T> {
        tx: Option<mpsc::SyncSender<T>>,
        signal: Signal,
    }
    pub struct Receiver<T> {
        rx: mpsc::Receiver<T>,
        signal: Signal,
        timer: OnceLock<Option<OwnedHandle>>,
    }

    pub fn channel<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
        let (tx, rx) = mpsc::sync_channel(capacity);
        let signal = Signal::default();
        let post = Post {
            tx: Some(tx),
            signal: signal.clone(),
        };
        (
            Arc::new(post),
            Receiver {
                rx,
                signal,
                timer: OnceLock::new(),
            },
        )
    }

    impl<T> Post<T> {
        fn notify(&self) {
            if let Some(Some(event)) = self.signal.get() {
                unsafe { SetEvent(event.as_raw_handle()) };
            }
        }

        pub fn try_send(&self, value: T) -> Result<(), mpsc::TrySendError<T>> {
            self.tx.as_ref().unwrap().try_send(value)?;
            self.notify();
            Ok(())
        }
    }

    impl<T> Drop for Post<T> {
        fn drop(&mut self) {
            drop(self.tx.take());
            self.notify();
        }
    }

    unsafe fn own(raw: HANDLE) -> Option<OwnedHandle> {
        (!raw.is_null()).then(|| OwnedHandle::from_raw_handle(raw))
    }

    impl<T> Receiver<T> {
        pub fn recv(&self) -> Result<T, mpsc::RecvError> {
            self.rx.recv()
        }

        pub fn try_recv(&self) -> Result<T, mpsc::TryRecvError> {
            self.rx.try_recv()
        }

        fn handles(&self) -> Option<[HANDLE; 2]> {
            let event = self
                .signal
                .get_or_init(|| unsafe { own(CreateEventW(null(), 0, 0, null())) })
                .as_ref()?;
            let timer = self
                .timer
                .get_or_init(|| unsafe {
                    own(CreateWaitableTimerExW(
                        null(),
                        null(),
                        CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                        TIMER_ALL_ACCESS,
                    ))
                })
                .as_ref()?;
            Some([event.as_raw_handle(), timer.as_raw_handle()])
        }

        pub fn recv_timeout(&self, wait: Duration) -> Result<T, mpsc::RecvTimeoutError> {
            use mpsc::RecvTimeoutError::{Disconnected, Timeout};
            if wait.is_zero() {
                return self.rx.recv_timeout(wait);
            }
            let start = Instant::now();
            let remaining = || wait.saturating_sub(start.elapsed());
            if let Some(handles) = self.handles() {
                let due = super::relative(remaining());
                if unsafe { SetWaitableTimer(handles[1], &due, 0, None, null(), 0) } != 0 {
                    loop {
                        // Check after publishing the event and after every signal.
                        // Several posts can share a signal, or it can be stale.
                        match self.rx.try_recv() {
                            Ok(value) => return Ok(value),
                            Err(mpsc::TryRecvError::Disconnected) => return Err(Disconnected),
                            Err(mpsc::TryRecvError::Empty) => (),
                        }
                        match unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) } {
                            WAIT_OBJECT_0 => (),
                            n if n == WAIT_OBJECT_0 + 1 => return Err(Timeout),
                            _ => break,
                        }
                    }
                }
            }
            self.rx.recv_timeout(remaining())
        }

        #[cfg(test)]
        pub fn precise(&self) -> bool {
            matches!(self.timer.get(), Some(Some(_)))
        }
    }
}
