use super::{Failure, refused};
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::{Duration, Instant},
};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use windows_sys::{
    Win32::{
        Foundation::{WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    w,
};

fn cancelled() -> Failure {
    refused("CANCELLED", "Cancelled before desktop dispatch.")
}

/// Hold the same logon-session mutex as the Python client through the entire async operation.
pub async fn occupy(
    cancel: &CancellationToken,
    writes: bool,
) -> Result<impl Drop + use<>, Failure> {
    let (ready, acquired) = oneshot::channel();
    let worker_cancel = cancel.clone();
    // A Win32 mutex must be released by its acquiring thread. Dropping the returned
    // channel on any async exit wakes that thread, including when the future is dropped.
    tokio::task::spawn_blocking(move || {
        if ready.is_closed() || worker_cancel.is_cancelled() {
            let _ = ready.send(Err(cancelled()));
            return;
        }
        let raw = unsafe {
            CreateMutexW(
                std::ptr::null(),
                0,
                w!("Local\\ReverieDesktopOperations.v1"),
            )
        };
        let unavailable = || {
            refused(
                "DESKTOP_LOCK_FAILED",
                "Windows desktop coordination failed.",
            )
        };
        if raw.is_null() {
            let _ = ready.send(Err(unavailable()));
            return;
        }
        let mutex = unsafe { OwnedHandle::from_raw_handle(raw) };
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if ready.is_closed() || worker_cancel.is_cancelled() {
                let _ = ready.send(Err(cancelled()));
                return;
            }
            match unsafe { WaitForSingleObject(mutex.as_raw_handle(), 50) } {
                status @ (WAIT_OBJECT_0 | WAIT_ABANDONED) => {
                    if status == WAIT_ABANDONED && writes {
                        let _ = ready.send(Err(Failure {
                            code: "DESKTOP_OWNER_INTERRUPTED",
                            message: "Another desktop owner ended unexpectedly. Observe again before sending input.",
                            uncertain: true,
                        }));
                    } else {
                        let (release, released) = oneshot::channel::<()>();
                        if ready.send(Ok(release)).is_ok() {
                            let _ = released.blocking_recv();
                        }
                    }
                    unsafe {
                        ReleaseMutex(mutex.as_raw_handle());
                    }
                    return;
                }
                WAIT_TIMEOUT if Instant::now() < deadline => continue,
                WAIT_TIMEOUT => {
                    let _ = ready.send(Err(refused(
                        "DESKTOP_BUSY",
                        "Another Reverie operation owns the desktop.",
                    )));
                }
                _ => {
                    let _ = ready.send(Err(unavailable()));
                }
            }
            return;
        }
    });
    // The blocking pool may itself be queued. Cancellation must not wait for
    // that worker or hand a newly acquired lease to a caller that already stopped.
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(cancelled()),
        result = acquired => result
            .map_err(|_| refused("DESKTOP_LOCK_FAILED", "The desktop lock worker stopped."))?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::task::{Context, Poll, Waker};

    #[test]
    fn cancellation_does_not_wait_for_a_queued_lock_worker() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            // Keep the only worker busy so this test never needs a real desktop lease.
            let (release, blocked) = std::sync::mpsc::channel::<()>();
            let (started, ready) = oneshot::channel();
            let blocker = tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                let _ = blocked.recv();
            });
            ready.await.unwrap();
            let cancel = CancellationToken::new();
            let mut claim = std::pin::pin!(occupy(&cancel, true));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(claim.as_mut().poll(&mut cx).is_pending());
            cancel.cancel();
            let outcome = claim.as_mut().poll(&mut cx);
            assert!(matches!(
                outcome,
                Poll::Ready(Err(Failure {
                    code: "CANCELLED",
                    uncertain: false,
                    ..
                }))
            ));
            drop(release);
            blocker.await.unwrap();
        });
    }
}
