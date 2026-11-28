//! A submission sent ahead goes to the queue from a thread of its own
//! (`VICTORY_SEND_THREAD=1`; off by default).
//!
//! The submitting thread is what a steady frame waits for: in a timeline of
//! the world (run av157tl) it ran 45 ms of a 46 ms frame while the card ran
//! 19. Of its work, the list that brings copies in the card's memory up to
//! date (some 770 hash passes and 1,000 copies a frame) and the calls that
//! put lists on the queue need nothing it does next: recording that list
//! took it 2.5 ms a frame, `ExecuteCommandLists` 1.9. What it takes out of
//! title memory and the copies' CPU sides stays on it, in order; only the
//! calls on the card's objects are left to this thread.
//!
//! The order of the queue is kept: everything on the drawing queue either
//! goes through here, in the order it was given, or waits until what was
//! given before has gone ([`drain`]): a submission waited for, a fetch on
//! the drawing queue, the tiles' mapping calls, a present, the fence's other
//! signals. The fence's values are given in order by the submitting thread,
//! under the submission lock, and signalled in that order.

use super::*;
use std::sync::atomic::AtomicU64;

/// What the thread does with the queue, given in order.
pub(super) struct Job(Box<dyn FnOnce(&Host)>);

// SAFETY: what jobs hold are D3D12 objects (free-threaded) and plain data;
// each job is run once, by the one thread.
unsafe impl Send for Job {}

struct Line {
    jobs: std::collections::VecDeque<Job>,
}

static LINE: Mutex<Line> = Mutex::new(Line {
    jobs: std::collections::VecDeque::new(),
});
/// Told when a job joins the line.
static MOVED: std::sync::Condvar = std::sync::Condvar::new();
/// Told when a job is done.
static DONE_MOVED: std::sync::Condvar = std::sync::Condvar::new();
/// Jobs given, and done.
static GIVEN: AtomicU64 = AtomicU64::new(0);
static DONE: AtomicU64 = AtomicU64::new(0);

/// Since the last frame line: microseconds the thread ran jobs, and
/// microseconds other threads waited for it ([`drain`]), and how often.
pub(super) static STATS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

thread_local! {
    static SENDER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether a submission sent ahead goes to the queue from this thread.
pub(super) fn on() -> bool {
    if upcheck::on() {
        return false;
    }
    #[cfg(feature = "diagnostics")]
    if timing() {
        return false;
    }
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_SEND_THREAD") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_SEND_THREAD").is_some_and(|v| v == "1"))
}

/// Gives `job` to the thread, behind every job given before.
pub(super) fn give(job: impl FnOnce(&Host) + 'static) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("victory-send".into()).spawn(run) {
            fail(format_args!("no thread to send submissions from ({e})"));
        }
    });
    let mut line = LINE.lock().unwrap_or_else(|e| e.into_inner());
    line.jobs.push_back(Job(Box::new(job)));
    GIVEN.fetch_add(1, Ordering::AcqRel);
    drop(line);
    MOVED.notify_one();
}

/// Returns when every job given so far is done: what goes to the queue
/// now goes behind them. (On the thread itself, at once.)
pub(crate) fn drain() {
    let mark = GIVEN.load(Ordering::Acquire);
    if DONE.load(Ordering::Acquire) >= mark || SENDER.with(std::cell::Cell::get) {
        return;
    }
    let began = std::time::Instant::now();
    let _waiting = crate::timeline::span("waiting for the sending thread");
    let mut line = LINE.lock().unwrap_or_else(|e| e.into_inner());
    while DONE.load(Ordering::Acquire) < mark {
        line = DONE_MOVED.wait(line).unwrap_or_else(|e| e.into_inner());
    }
    drop(line);
    STATS[1].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
    STATS[2].fetch_add(1, Ordering::Relaxed);
}

fn run() {
    crate::cores::keep_on_fast_cores("victory-send");
    SENDER.with(|s| s.set(true));
    let Some(host) = host() else {
        fail(format_args!("the thread that sends submissions found no host"));
    };
    loop {
        let job = {
            let mut line = LINE.lock().unwrap_or_else(|e| e.into_inner());
            loop {
                if let Some(job) = line.jobs.pop_front() {
                    break job;
                }
                line = MOVED.wait(line).unwrap_or_else(|e| e.into_inner());
            }
        };
        let began = std::time::Instant::now();
        {
            let _sending = crate::timeline::span("the sending thread: a submission");
            (job.0)(host);
        }
        STATS[0].fetch_add(began.elapsed().as_micros() as u64, Ordering::Relaxed);
        // Under the lock, so that a drain that looked finds it told.
        let line = LINE.lock().unwrap_or_else(|e| e.into_inner());
        DONE.fetch_add(1, Ordering::AcqRel);
        drop(line);
        DONE_MOVED.notify_all();
    }
}
