//! One tracing setup for every binary.
//!
//! Filter with `VICTORY_LOG` (falls back to `RUST_LOG`), e.g.
//! `VICTORY_LOG=victory_loader=trace,info`. Debug and trace output exist
//! only in builds with the `diagnostics` feature; a plain release build
//! logs info and above whatever the filter asks for.
//!
//! Lines are written by a thread of their own ([`Lines`]): the threads that
//! log (the one that shows frames among them, which logs a few hundred
//! lines of figures every 5 s) only format theirs. Errors are written at
//! once, after what was logged before them.

use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Mutex, OnceLock};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

pub fn init(default_level: &str) {
    let filter = std::env::var("VICTORY_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(default_level));
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                // Colours only for a console, as the plain stderr writer chose.
                .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
                .with_writer(Lines),
        )
        .try_init();
}

/// What the writing thread is sent: a line, or a wait until all before it
/// are written.
enum Message {
    Line(Vec<u8>),
    Flush(SyncSender<()>),
}

/// The writing thread's queue, started on first use; `None` if the thread
/// could not be started (lines are then written where they are logged).
fn queue() -> Option<&'static Mutex<Sender<Message>>> {
    static QUEUE: OnceLock<Option<Mutex<Sender<Message>>>> = OnceLock::new();
    QUEUE
        .get_or_init(|| {
            let (send, receive) = channel();
            std::thread::Builder::new()
                .name("victory-log".into())
                .spawn(move || write_lines(receive))
                .ok()
                .map(|_| Mutex::new(send))
        })
        .as_ref()
}

fn write_lines(receive: Receiver<Message>) {
    let mut err = std::io::stderr();
    while let Ok(message) = receive.recv() {
        match message {
            Message::Line(line) => {
                let _ = err.write_all(&line);
            }
            Message::Flush(done) => {
                let _ = err.flush();
                let _ = done.send(());
            }
        }
    }
}

/// Sends `message`; false if there is no writing thread.
fn send(message: Message) -> bool {
    queue().is_some_and(|q| q.lock().unwrap_or_else(|e| e.into_inner()).send(message).is_ok())
}

/// Waits until every line logged so far is written.
pub fn flush() {
    let (done, wait) = sync_channel(1);
    if send(Message::Flush(done)) {
        let _ = wait.recv_timeout(std::time::Duration::from_secs(2));
    }
}

/// The writer of each event: its line, sent whole when the event is
/// formatted.
struct Lines;

/// One event's line.
struct Line {
    bytes: Vec<u8>,
    error: bool,
}

impl Write for Line {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        let bytes = std::mem::take(&mut self.bytes);
        if bytes.is_empty() {
            return;
        }
        if !send(Message::Line(bytes.clone())) {
            let _ = std::io::stderr().write_all(&bytes);
            return;
        }
        if self.error {
            // A crash may follow: written before going on.
            flush();
        }
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Lines {
    type Writer = Line;

    fn make_writer(&'a self) -> Line {
        Line { bytes: Vec::new(), error: false }
    }

    fn make_writer_for(&'a self, meta: &tracing::Metadata<'_>) -> Line {
        Line { bytes: Vec::with_capacity(256), error: *meta.level() == tracing::Level::ERROR }
    }
}

/// Flushes the log when dropped: kept by `main` so that its last lines are
/// written before the process ends.
pub struct FlushOnDrop;

impl Drop for FlushOnDrop {
    fn drop(&mut self) {
        flush();
    }
}
