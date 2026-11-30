//! Everything that differs between native targets and `wasm32`.
//!
//! This is the only module in the crate that may use
//! `cfg(target_arch = "wasm32")`, and the only one that may call
//! `Instant::now`, `thread::spawn`, `thread::Builder::spawn` or
//! `available_parallelism`: the crate's `clippy.toml` bans them everywhere
//! else. Stable `wasm32-unknown-unknown` has no threads and `Instant::now`
//! panics there, so on `wasm32` this module reports one thread and a clock
//! that always reads 0, and never starts a thread.

#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::{available_threads, now_ns, spawn_worker};
#[cfg(target_arch = "wasm32")]
pub(crate) use wasm::{available_threads, now_ns, spawn_worker};

/// Whether this target can run worker threads. `false` on `wasm32`.
pub(crate) const HAS_THREADS: bool = !cfg!(target_arch = "wasm32");

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::io;
    use std::sync::OnceLock;
    use std::thread::JoinHandle;
    use std::time::Instant;

    /// Stack size of a worker thread. Virtual: the OS commits pages lazily.
    const WORKER_STACK_BYTES: usize = 2 * 1024 * 1024;

    /// Logical cores the OS reports, at least 1.
    #[allow(
        clippy::disallowed_methods,
        reason = "platform.rs is the one place that probes the core count"
    )]
    pub(crate) fn available_threads() -> u32 {
        std::thread::available_parallelism()
            .map_or(1, |n| u32::try_from(n.get()).unwrap_or(u32::MAX))
    }

    /// Monotonic nanoseconds since the first call in this process.
    #[allow(
        clippy::disallowed_methods,
        reason = "platform.rs is the one place that reads the clock"
    )]
    pub(crate) fn now_ns() -> u64 {
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        let origin = *ORIGIN.get_or_init(Instant::now);
        u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
    }

    /// Starts a named worker thread with the pool's stack size.
    #[allow(
        clippy::disallowed_methods,
        reason = "platform.rs is the one place that starts threads"
    )]
    pub(crate) fn spawn_worker(
        name: String,
        body: impl FnOnce() + Send + 'static,
    ) -> io::Result<JoinHandle<()>> {
        std::thread::Builder::new()
            .name(name)
            .stack_size(WORKER_STACK_BYTES)
            .spawn(body)
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use std::io;
    use std::thread::JoinHandle;

    /// `available_parallelism` must not be called here: there are no threads.
    pub(crate) fn available_threads() -> u32 {
        1
    }

    /// `Instant::now` panics on `wasm32-unknown-unknown`.
    pub(crate) fn now_ns() -> u64 {
        0
    }

    /// Never reached: every budget is forced to one thread on `wasm32`
    /// (`HAS_THREADS`), so a pool has no workers to start.
    pub(crate) fn spawn_worker(
        _name: String,
        _body: impl FnOnce() + Send + 'static,
    ) -> io::Result<JoinHandle<()>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "wasm32 has no worker threads",
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn clock_never_goes_back() {
        let mut last = now_ns();
        for _ in 0..1_000 {
            let now = now_ns();
            assert!(now >= last, "{now} < {last}");
            last = now;
        }
    }

    #[test]
    fn reports_at_least_one_thread() {
        assert!(available_threads() >= 1);
    }

    #[test]
    fn worker_runs_its_body_on_a_named_thread() {
        let (send, receive) = mpsc::channel();
        let handle = spawn_worker("exitium-test-worker".to_owned(), move || {
            let name = std::thread::current().name().map(str::to_owned);
            send.send(name).expect("receiver alive");
        })
        .expect("spawn a worker");
        handle.join().expect("worker body does not panic");
        assert_eq!(
            receive.recv().expect("body ran").as_deref(),
            Some("exitium-test-worker")
        );
    }
}
