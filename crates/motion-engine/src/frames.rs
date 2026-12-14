//! The background frame renderer: one worker thread that renders the frames the adapter asks for, so the caller (the UI
//! thread) never waits for pixels.
//!
//! Ownership is plain and safe. The `Session` stays with its single owner (`MotionEngine`); the worker never sees it. What
//! reaches the worker is a *job*: a `Send + 'static` closure from `Session::thumbnail_job`, which owns clones of the
//! `Arc`s it reads (the immutable project snapshot, the footage and expression hosts, and the session's layer cache,
//! which is how EffectCraft's own frontends render off the UI thread). Edits replace the session's project `Arc`, so a
//! job keeps rendering the snapshot it was made from and a later edit cannot change it half way.
//!
//! Scheduling is latest wins with no duplicates: at most one job runs and one waits. A new request replaces the waiting
//! one (the replaced frame is never rendered), and a request for what is already running or waiting is not queued twice.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use crate::{Frame, ItemId};

/// What a render job answers: width, height and opaque RGBA rows (the shape of `Session::thumbnail_job`). `None`: the
/// project was closed while the job waited, so there is nothing to show.
pub(crate) type Job = Box<dyn FnOnce() -> Option<(u32, u32, Vec<u8>)> + Send>;

/// Which frame a request is for: composition, [`crate::MotionEngine::revision`], time (`f64` bits) and size.
pub(crate) type Key = (ItemId, u64, u64, u32);

/// Called from the worker thread when a frame is done (the UI uses it to ask for a repaint).
pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

/// Why a job gave no frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The job panicked; the worker thread survived and takes the next job.
    Panicked,
    /// The job had nothing to render (the project was closed).
    NoPixels,
}

/// A finished job.
pub(crate) struct Done {
    pub key: Key,
    pub result: Result<Frame, Failure>,
    /// How long the job ran, in milliseconds.
    pub render_ms: f64,
}

#[derive(Default)]
struct State {
    pending: Option<(Key, Job)>,
    in_flight: Option<Key>,
    done: Vec<Done>,
    shutdown: bool,
    wake: Option<Wake>,
}

struct Shared {
    state: Mutex<State>,
    work: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic never happens while the lock is held (jobs run outside it), but a poisoned lock would still be usable.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The worker thread and its queue. Dropping it tells the thread to stop once the job it is running (if any) is done;
/// a waiting job is discarded without running.
pub(crate) struct FrameWorker {
    shared: Arc<Shared>,
    handle: JoinHandle<()>,
}

impl FrameWorker {
    pub fn spawn() -> Result<Self, String> {
        let shared = Arc::new(Shared { state: Mutex::new(State::default()), work: Condvar::new() });
        let for_thread = shared.clone();
        let handle = thread::Builder::new().name("motion-frames".to_owned()).spawn(move || run(&for_thread)).map_err(|e| e.to_string())?;
        Ok(Self { shared, handle })
    }

    /// Whether the thread is still running (it only stops when dropped, or if it died).
    pub fn alive(&self) -> bool {
        !self.handle.is_finished()
    }

    pub fn set_wake(&self, wake: Option<Wake>) {
        self.shared.lock().wake = wake;
    }

    /// Whether `key` is the job running or the one waiting.
    pub fn has(&self, key: Key) -> bool {
        let st = self.shared.lock();
        st.in_flight == Some(key) || st.pending.as_ref().is_some_and(|(k, _)| *k == key)
    }

    /// Queues `job` for `key`, replacing a waiting job. Returns whether a waiting job was replaced (it will not run).
    pub fn submit(&self, key: Key, job: Job) -> bool {
        let replaced = self.shared.lock().pending.replace((key, job)).is_some();
        self.shared.work.notify_one();
        replaced
    }

    /// The jobs that finished since the last call, oldest first.
    pub fn take_done(&self) -> Vec<Done> {
        std::mem::take(&mut self.shared.lock().done)
    }

    /// Whether a job is running or waiting, or a finished one has not been taken.
    pub fn busy(&self) -> bool {
        let st = self.shared.lock();
        st.pending.is_some() || st.in_flight.is_some() || !st.done.is_empty()
    }
}

impl Drop for FrameWorker {
    fn drop(&mut self) {
        let waiting = {
            let mut st = self.shared.lock();
            st.shutdown = true;
            st.pending.take()
        };
        self.shared.work.notify_all();
        // Dropped outside the lock: it releases the project snapshot the job held.
        drop(waiting);
    }
}

/// The worker thread's loop: take the waiting job, run it outside the lock, publish the result, wake the caller.
fn run(shared: &Shared) {
    loop {
        let Some((key, job)) = next_job(shared) else { return };
        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(job));
        let render_ms = started.elapsed().as_secs_f64() * 1000.0;
        let result = match outcome {
            Ok(Some((width, height, rgba))) => Ok(Frame { width, height, rgba }),
            Ok(None) => Err(Failure::NoPixels),
            Err(_) => Err(Failure::Panicked),
        };
        let wake = {
            let mut st = shared.lock();
            st.in_flight = None;
            st.done.push(Done { key, result, render_ms });
            st.wake.clone()
        };
        if let Some(wake) = wake {
            wake();
        }
    }
}

/// Blocks until a job is waiting (and marks it as running), or returns `None` on shutdown.
fn next_job(shared: &Shared) -> Option<(Key, Job)> {
    let mut st = shared.lock();
    loop {
        if st.shutdown {
            return None;
        }
        if let Some((key, job)) = st.pending.take() {
            st.in_flight = Some(key);
            return Some((key, job));
        }
        st = shared.work.wait(st).unwrap_or_else(PoisonError::into_inner);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    fn key(n: u64) -> Key {
        (ItemId(1), n, 0, 0)
    }

    fn px() -> Option<(u32, u32, Vec<u8>)> {
        Some((1, 1, vec![1, 2, 3, 255]))
    }

    /// Waits until the worker has nothing running or waiting.
    fn settle(w: &FrameWorker) {
        for _ in 0..5000 {
            let idle = {
                let st = w.shared.lock();
                st.pending.is_none() && st.in_flight.is_none()
            };
            if idle {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("the worker did not settle");
    }

    fn wait_running(w: &FrameWorker, k: Key) {
        for _ in 0..5000 {
            let running = w.shared.lock().in_flight == Some(k);
            if running {
                return;
            }
            thread::sleep(Duration::from_millis(1));
        }
        panic!("the job did not start");
    }

    #[test]
    fn a_job_runs_on_the_worker_thread_not_the_callers() {
        let w = FrameWorker::spawn().expect("spawn");
        let caller = thread::current().id();
        let (tx, rx) = mpsc::channel();
        w.submit(
            key(1),
            Box::new(move || {
                tx.send(thread::current().id()).ok();
                px()
            }),
        );
        let ran_on = rx.recv_timeout(Duration::from_secs(5)).expect("the job ran");
        assert_ne!(ran_on, caller);
        settle(&w);
        let done = w.take_done();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].key, key(1));
        assert_eq!(done[0].result.as_ref().map(|f| f.rgba.clone()), Ok(vec![1, 2, 3, 255]));
    }

    #[test]
    fn the_latest_request_wins_and_a_replaced_one_never_runs() {
        let w = FrameWorker::spawn().expect("spawn");
        let ran = Arc::new(Mutex::new(Vec::<u64>::new()));
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let log = |n: u64, ran: &Arc<Mutex<Vec<u64>>>| {
            let ran = ran.clone();
            move || {
                ran.lock().unwrap_or_else(PoisonError::into_inner).push(n);
            }
        };
        // A runs and is held at the gate.
        let a = log(1, &ran);
        assert!(!w.submit(
            key(1),
            Box::new(move || {
                a();
                gate_rx.recv_timeout(Duration::from_secs(5)).ok();
                px()
            })
        ));
        wait_running(&w, key(1));
        // B waits, then C replaces B.
        let b = log(2, &ran);
        assert!(!w.submit(
            key(2),
            Box::new(move || {
                b();
                px()
            })
        ));
        let c = log(3, &ran);
        assert!(
            w.submit(
                key(3),
                Box::new(move || {
                    c();
                    px()
                })
            ),
            "C replaced the waiting B"
        );
        assert!(w.has(key(1)) && w.has(key(3)) && !w.has(key(2)), "running and waiting are known; the replaced one is not");
        gate_tx.send(()).expect("release A");
        settle(&w);
        assert_eq!(*ran.lock().unwrap_or_else(PoisonError::into_inner), vec![1, 3], "B was never rendered");
        let keys: Vec<Key> = w.take_done().iter().map(|d| d.key).collect();
        assert_eq!(keys, vec![key(1), key(3)]);
        assert!(!w.has(key(1)) && !w.has(key(3)) && !w.busy());
    }

    #[test]
    fn a_panicking_job_is_reported_and_the_worker_goes_on() {
        let w = FrameWorker::spawn().expect("spawn");
        w.submit(key(1), Box::new(|| panic!("a render bug")));
        settle(&w);
        w.submit(key(2), Box::new(px));
        settle(&w);
        let done = w.take_done();
        assert_eq!(done.len(), 2);
        assert_eq!(done[0].result.as_ref().err(), Some(&Failure::Panicked));
        assert!(done[1].result.is_ok(), "the next job still ran");
        assert!(w.alive());
    }

    #[test]
    fn a_job_with_nothing_to_render_is_a_failure_not_a_frame() {
        let w = FrameWorker::spawn().expect("spawn");
        w.submit(key(1), Box::new(|| None));
        settle(&w);
        assert_eq!(w.take_done()[0].result.as_ref().err(), Some(&Failure::NoPixels));
    }

    #[test]
    fn the_wake_callback_runs_after_each_finished_job() {
        let w = FrameWorker::spawn().expect("spawn");
        let woken = Arc::new(AtomicUsize::new(0));
        let counter = woken.clone();
        w.set_wake(Some(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })));
        w.submit(key(1), Box::new(px));
        settle(&w);
        for _ in 0..2000 {
            if woken.load(Ordering::SeqCst) == 1 {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn dropping_the_worker_discards_a_waiting_job() {
        let w = FrameWorker::spawn().expect("spawn");
        let (gate_tx, gate_rx) = mpsc::channel::<()>();
        let ran_later = Arc::new(AtomicUsize::new(0));
        w.submit(
            key(1),
            Box::new(move || {
                gate_rx.recv_timeout(Duration::from_secs(5)).ok();
                px()
            }),
        );
        wait_running(&w, key(1));
        let flag = ran_later.clone();
        w.submit(
            key(2),
            Box::new(move || {
                flag.fetch_add(1, Ordering::SeqCst);
                px()
            }),
        );
        let shared = w.shared.clone();
        drop(w);
        gate_tx.send(()).expect("release the running job");
        for _ in 0..2000 {
            let idle = shared.lock().in_flight.is_none();
            if idle {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(20));
        assert_eq!(ran_later.load(Ordering::SeqCst), 0, "the waiting job was discarded, not run");
    }
}
