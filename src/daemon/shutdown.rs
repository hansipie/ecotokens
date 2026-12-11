//! Process-wide shutdown request, set by SIGTERM/SIGINT.
//!
//! `watch --stop`, `stop_orphan_watchers`, the session-end hook and systemd all
//! stop a watcher with SIGTERM. Without a handler the process dies wherever it
//! is, possibly in the middle of a tantivy commit or between the commit and the
//! save of the side files (timestamps, semantic manifest, HNSW index), which
//! leaves the index out of step with them. With [`install`], the first signal
//! only sets a flag: the watcher loops see it and stop, and an indexing run in
//! progress stops walking, commits what it did and saves its side files. A
//! second signal terminates the process at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

fn shared() -> &'static Arc<AtomicBool> {
    static REQUESTED: OnceLock<Arc<AtomicBool>> = OnceLock::new();
    REQUESTED.get_or_init(|| Arc::new(AtomicBool::new(false)))
}

/// The flag a signal sets. Pass it to code that must stop early.
pub fn flag() -> &'static AtomicBool {
    shared()
}

/// True once a shutdown signal has been received.
pub fn requested() -> bool {
    shared().load(Ordering::Relaxed)
}

/// Makes SIGTERM and SIGINT request a graceful shutdown instead of killing the
/// process; a second signal of either kind exits with status 1.
#[cfg(unix)]
pub fn install() -> std::io::Result<()> {
    use signal_hook::consts::{SIGINT, SIGTERM};
    use signal_hook::flag;
    for signal in [SIGTERM, SIGINT] {
        // Registered first, so it sees the flag as the previous signal left it.
        flag::register_conditional_shutdown(signal, 1, Arc::clone(shared()))?;
        flag::register(signal, Arc::clone(shared()))?;
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn install() -> std::io::Result<()> {
    Ok(())
}
