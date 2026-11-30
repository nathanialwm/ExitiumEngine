//! [`TaskPool`]: the worker threads and their lifecycle.
//!
//! A pool built with a budget of `threads` starts `threads - 1` workers named
//! `exitium-worker-0`, `exitium-worker-1`, and so on. The thread that calls
//! into the pool is the last runner: it helps run jobs while it waits. With
//! one thread there are no workers and jobs run inline on the caller.
//!
//! # Worker lifecycle
//!
//! A worker loops until the pool shuts down: look for a job, and when there is
//! none, go idle. Idle means spinning for [`SPIN_NS`] (a job that arrives
//! within it is picked up without a syscall), then parking on the sleep
//! condvar until new work is announced or the pool shuts down. Parked workers
//! use no CPU.
//!
//! Dropping the pool sets `shutdown`, wakes every parked worker and joins
//! them all, so no thread outlives its pool. A drop on one of the pool's own
//! workers skips joining that worker (a thread cannot join itself); it exits
//! as soon as its current job returns.
//!
//! # Sleep protocol
//!
//! Work is announced by bumping `Sleep::epoch`. A worker about to park reads
//! the epoch, scans once more, then parks under the sleep lock only while the
//! epoch is unchanged. It counts itself in `sleepers` first, so a producer
//! that bumps the epoch and then sees `sleepers > 0` takes the lock and
//! notifies. Both sides use `SeqCst`, so either the producer sees the sleeper
//! or the worker sees the new epoch: no wakeup is lost. (The producer side
//! arrives with the job queues in #27; until then only shutdown wakes a
//! worker.) Shutdown sets its flag before taking the lock to notify, and a
//! worker checks the flag under that lock, so shutdown is never missed
//! either.
//!
//! Lock order: the sleep lock is never held together with any other lock, and
//! never around user code.

use std::fmt;
use std::hint;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};

use crate::budget::{ResolvedBudget, ThreadBudget};
use crate::platform;
use crate::stats::{PoolStats, ThreadCounters};

/// How long an idle worker spins before it parks. Correctness never depends
/// on it, only latency and idle CPU. Miri runs threads slowly and has a
/// virtual clock, so it parks at once.
const SPIN_NS: u64 = if cfg!(miri) { 0 } else { 20_000 };

/// Source of process-unique pool ids.
static NEXT_POOL_ID: AtomicU32 = AtomicU32::new(1);

/// One pool of worker threads, sized by a [`ThreadBudget`].
///
/// The pool owns its workers: dropping it stops and joins them. Share it as
/// `Arc<TaskPool>`; it is `Send + Sync`.
pub struct TaskPool {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
    resolved: ResolvedBudget,
    id: u32,
}

/// State shared by the pool owner and every worker.
struct Shared {
    sleep: Sleep,
    shutdown: AtomicBool,
    /// One slot per worker, then one shared by threads that are not workers.
    stats: Box<[ThreadCounters]>,
    /// `platform::now_ns()` when the pool was created.
    born: u64,
}

/// Where idle workers park (see "Sleep protocol" in the module docs).
#[derive(Default)]
struct Sleep {
    lock: Mutex<()>,
    condvar: Condvar,
    /// Workers parked or about to park.
    sleepers: AtomicU32,
    /// Bumped whenever new work is announced.
    epoch: AtomicU64,
}

impl TaskPool {
    /// Builds a pool for `budget`, recorded with [`BudgetSource::Explicit`]
    /// (tests and benches). The engine builds its pool with
    /// [`from_resolved`](Self::from_resolved) so the stats keep where the
    /// budget came from.
    ///
    /// # Panics
    ///
    /// If the OS refuses to start a worker thread. Workers already started are
    /// stopped and joined first.
    ///
    /// [`BudgetSource::Explicit`]: crate::BudgetSource::Explicit
    pub fn new(budget: ThreadBudget) -> Self {
        Self::from_resolved(ResolvedBudget::explicit(budget))
    }

    /// Builds a pool for a resolved budget and starts its
    /// `budget.workers()` worker threads.
    ///
    /// On a target without threads (`wasm32`) a budget above one thread is
    /// replaced by one thread with [`BudgetSource::Platform`].
    ///
    /// # Panics
    ///
    /// If the OS refuses to start a worker thread. Workers already started are
    /// stopped and joined first.
    ///
    /// [`BudgetSource::Platform`]: crate::BudgetSource::Platform
    pub fn from_resolved(resolved: ResolvedBudget) -> Self {
        let resolved = resolved.fit_platform(platform::HAS_THREADS);
        let workers = resolved.budget.workers();
        let shared = Arc::new(Shared {
            sleep: Sleep::default(),
            shutdown: AtomicBool::new(false),
            stats: (0..=workers).map(|_| ThreadCounters::default()).collect(),
            born: platform::now_ns(),
        });
        let mut pool = Self {
            shared,
            workers: Vec::with_capacity(workers as usize),
            resolved,
            id: NEXT_POOL_ID.fetch_add(1, Ordering::Relaxed),
        };
        for index in 0..workers {
            let shared = Arc::clone(&pool.shared);
            let name = format!("exitium-worker-{index}");
            match platform::spawn_worker(name, move || run_worker(&shared, index as usize)) {
                Ok(handle) => pool.workers.push(handle),
                // Unwinding drops `pool`, which joins the workers started so far.
                Err(err) => {
                    panic!(
                        "exitium_tasks: cannot start worker thread exitium-worker-{index}: {err}"
                    )
                }
            }
        }
        pool
    }

    /// Job runners, including the calling thread. At least 1.
    #[doc(alias = "thread_count")]
    pub fn threads(&self) -> u32 {
        self.resolved.budget.threads()
    }

    /// Worker threads: `threads() - 1`. 0 means jobs run inline.
    pub fn worker_count(&self) -> u32 {
        self.resolved.budget.workers()
    }

    /// The budget this pool was built with.
    pub fn budget(&self) -> &ThreadBudget {
        &self.resolved.budget
    }

    /// The budget with the core count and the rule that chose it.
    pub fn resolved(&self) -> &ResolvedBudget {
        &self.resolved
    }

    /// A momentary snapshot of the pool's counters. Cheap, lock-free and
    /// callable from any thread.
    pub fn stats(&self) -> PoolStats {
        PoolStats::collect(
            self.id,
            &self.resolved,
            self.shared.born,
            &self.shared.stats,
            platform::now_ns,
        )
    }
}

impl Drop for TaskPool {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::Release);
        {
            let _guard = lock(&self.shared.sleep.lock);
            self.shared.sleep.condvar.notify_all();
        }
        let current = thread::current().id();
        for handle in self.workers.drain(..) {
            if handle.thread().id() == current {
                continue;
            }
            // Job panics are caught inside jobs, so a worker can only panic
            // through a bug in this crate. Its payload is dropped here: a
            // panicking drop would abort if the pool is dropped while
            // unwinding.
            let _ = handle.join();
        }
    }
}

impl fmt::Debug for TaskPool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskPool")
            .field("id", &self.id)
            .field("threads", &self.threads())
            .field("source", &self.resolved.source)
            .finish_non_exhaustive()
    }
}

/// The body of worker thread `exitium-worker-{index}`.
fn run_worker(shared: &Shared, index: usize) {
    // TODO(#65): enter an `exitium_tasks::worker` span here behind the
    // `profiling` feature, so each worker gets its own profiler lane.
    let counters = &shared.stats[index];
    while !shared.shutdown.load(Ordering::Acquire) {
        // TODO(#27): run a job when one is found (own deque back, injector
        // front, then steal) and go idle only when none is.
        shared.idle(counters);
    }
}

impl Shared {
    /// Spins for up to [`SPIN_NS`], then parks until new work is announced or
    /// the pool shuts down. Returns early on shutdown.
    fn idle(&self, counters: &ThreadCounters) {
        // Never reached on wasm32 (no workers), where the clock reads 0 and
        // this loop would not end.
        let spin_start = platform::now_ns();
        loop {
            // TODO(#27): also return when a queue scan finds a job.
            if self.shutdown.load(Ordering::Acquire) {
                return;
            }
            if platform::now_ns().saturating_sub(spin_start) >= SPIN_NS {
                break;
            }
            hint::spin_loop();
        }

        let epoch = self.sleep.epoch.load(Ordering::SeqCst);
        // TODO(#27): scan the queues once more here, after reading `epoch`,
        // and return if one has a job.
        let mut guard = lock(&self.sleep.lock);
        self.sleep.sleepers.fetch_add(1, Ordering::SeqCst);
        counters.parked.start(platform::now_ns());
        while self.sleep.epoch.load(Ordering::SeqCst) == epoch
            && !self.shutdown.load(Ordering::Acquire)
        {
            guard = self
                .sleep
                .condvar
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
        counters.parked.stop(platform::now_ns());
        self.sleep.sleepers.fetch_sub(1, Ordering::SeqCst);
        drop(guard);
    }
}

/// Locks `mutex`, recovering it if a panic poisoned it. No user code runs
/// under the pool's locks, so the data behind them is never half-updated.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::sync::Weak;
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;
    use crate::budget::BudgetSource;
    use crate::stats::PoolMode;

    /// The budget matrix every runtime test runs on: inline (the wasm proxy),
    /// two threads, min-spec, and eight threads (oversubscribed on small
    /// machines).
    fn budgets() -> [ThreadBudget; 4] {
        [
            ThreadBudget::single(),
            ThreadBudget::fixed(2),
            ThreadBudget::min_spec(),
            ThreadBudget::fixed(8),
        ]
    }

    /// Runs `test` on its own thread and fails if it does not finish within
    /// `limit`, so a hang fails the test instead of stalling CI.
    #[allow(
        clippy::disallowed_methods,
        reason = "a test watchdog needs a detached thread it can abandon"
    )]
    fn with_watchdog(limit: Duration, test: impl FnOnce() + Send + 'static) {
        let (done, finished) = mpsc::channel();
        let runner = thread::spawn(move || {
            test();
            let _ = done.send(());
        });
        match finished.recv_timeout(limit) {
            Ok(()) => runner.join().expect("test thread panicked"),
            // The sender was dropped without sending: the test panicked.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                if let Err(payload) = runner.join() {
                    std::panic::resume_unwind(payload);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("test hung for over {limit:?}"),
        }
    }

    /// Whether every worker of `pool` has started its parked period.
    /// (`sleepers` is not enough: a worker counts itself there just before it
    /// starts the clock.)
    fn all_parked(pool: &TaskPool) -> bool {
        let workers = pool.worker_count() as usize;
        pool.shared.stats[..workers]
            .iter()
            .all(|slot| slot.parked.is_active())
    }

    fn wait_until_all_parked(pool: &TaskPool) {
        while !all_parked(pool) {
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn elapsed_since(start_ns: u64) -> Duration {
        Duration::from_nanos(platform::now_ns() - start_ns)
    }

    #[test]
    fn task_pool_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TaskPool>();
    }

    #[test]
    fn spawns_threads_minus_one_named_workers() {
        for budget in budgets() {
            let pool = TaskPool::new(budget.clone());
            assert_eq!(pool.threads(), budget.threads());
            assert_eq!(pool.worker_count(), budget.threads() - 1);
            assert_eq!(pool.workers.len(), pool.worker_count() as usize);
            assert_eq!(pool.budget(), &budget);
            assert_eq!(pool.resolved().source, BudgetSource::Explicit);
            let mode = if budget.workers() == 0 {
                PoolMode::Inline
            } else {
                PoolMode::Threaded
            };
            assert_eq!(pool.stats().mode, mode);
            for (index, handle) in pool.workers.iter().enumerate() {
                let expected = format!("exitium-worker-{index}");
                assert_eq!(handle.thread().name(), Some(expected.as_str()));
            }
        }
    }

    /// Creates and drops one pool, and checks that no worker outlived it.
    fn start_stop(budget: &ThreadBudget) {
        let pool = TaskPool::new(budget.clone());
        let shared: Weak<Shared> = Arc::downgrade(&pool.shared);
        drop(pool);
        // Every worker held an `Arc<Shared>` until its thread ended, so none
        // survived the drop.
        assert_eq!(shared.strong_count(), 0, "{budget:?}");
    }

    /// Starts `count` plain threads that exit at once and joins them: the OS
    /// cost that a pool cycle with `count` workers cannot go below.
    #[allow(
        clippy::disallowed_methods,
        reason = "bare OS threads are the baseline the pool is compared with"
    )]
    fn bare_threads_cycle(count: u32) {
        let threads: Vec<_> = (0..count).map(|_| thread::spawn(|| {})).collect();
        for thread in threads {
            thread.join().expect("an empty thread body cannot panic");
        }
    }

    /// Spec: pool create and drop 100 times, with no leaked thread and no
    /// hang, and a min-spec cycle that is cheap.
    ///
    /// "Cheap" is a ratio, not the spec's absolute 1 s for 100 cycles: under
    /// load (parallel builds, or a virus scan of the fresh test binary on
    /// Windows) every thread start and join waits for the scheduler, and 100
    /// cycles were measured at 1.3 s to 12 s with this code. Each min-spec
    /// cycle is interleaved with a cycle of bare threads, so both see the
    /// same load. The absolute ceiling (2 ms per cycle) is a #30 benchmark.
    #[test]
    fn start_stop_repeated_without_leak_or_hang() {
        let cycles = if cfg!(miri) { 3 } else { 100 };
        with_watchdog(Duration::from_secs(60), move || {
            for budget in budgets() {
                if budget != ThreadBudget::min_spec() || cfg!(miri) {
                    (0..cycles).for_each(|_| start_stop(&budget));
                    continue;
                }
                let (mut pool_ns, mut bare_ns) = (0, 0);
                for _ in 0..cycles {
                    let start = platform::now_ns();
                    start_stop(&budget);
                    let middle = platform::now_ns();
                    bare_threads_cycle(budget.workers());
                    pool_ns += middle - start;
                    bare_ns += platform::now_ns() - middle;
                }
                // Measured ratio: 0.5 to 1.2 (about 25 ms for 100 cycles of
                // each). A wait that a notify does not end (a timed wait,
                // polling) adds about a millisecond or more per cycle and
                // fails this on a quiet machine; an injected 2 ms sleep in
                // `drop` did. Heavy load inflates the baseline, which makes
                // the check less sensitive but never fails it spuriously.
                let (pool, bare) = (Duration::from_nanos(pool_ns), Duration::from_nanos(bare_ns));
                assert!(
                    pool <= 3 * bare + Duration::from_millis(20),
                    "{cycles} min-spec cycles took {pool:?}; bare threads took {bare:?}"
                );
            }
        });
    }

    /// Spec I7: a drop with parked workers returns within 100 ms (it takes
    /// about 1 ms). The slowest of several drops is checked, so a wakeup that
    /// is only sometimes late (a timed wait in place of a notify) still fails.
    #[test]
    #[cfg_attr(miri, ignore = "times wall-clock work")]
    fn drop_with_parked_workers_returns_quickly() {
        with_watchdog(Duration::from_secs(30), || {
            for budget in budgets() {
                let slowest = (0..5)
                    .map(|_| {
                        let pool = TaskPool::new(budget.clone());
                        wait_until_all_parked(&pool);
                        let start = platform::now_ns();
                        drop(pool);
                        elapsed_since(start)
                    })
                    .max()
                    .expect("five drops");
                assert!(
                    slowest < Duration::from_millis(100),
                    "{budget:?}: slowest drop {slowest:?}"
                );
            }
        });
    }

    #[test]
    #[cfg_attr(miri, ignore = "measures a wall-clock idle window")]
    fn idle_workers_stay_parked() {
        with_watchdog(Duration::from_secs(30), || {
            let pool = TaskPool::new(ThreadBudget::min_spec());
            wait_until_all_parked(&pool);
            let before = pool.stats();
            thread::sleep(Duration::from_millis(250));
            let after = pool.stats();

            let window = after.uptime_ns - before.uptime_ns;
            assert!(window > 0);
            for (b, a) in before.workers_detail.iter().zip(&after.workers_detail) {
                let parked = a.parked_ns - b.parked_ns;
                assert!(
                    parked as f64 >= 0.95 * window as f64,
                    "worker {} parked {parked} of {window} ns",
                    a.index
                );
            }
        });
    }

    /// Snapshots taken from several threads while the workers start and park
    /// stay consistent: no period exceeds the uptime and nothing shrinks.
    /// This catches a clock read in the wrong order (round 1 of PR #299).
    #[test]
    fn concurrent_snapshots_stay_consistent() {
        let rounds = if cfg!(miri) { 1 } else { 20 };
        let min_snapshots = if cfg!(miri) { 5 } else { 100 };
        let poll = move |pool: &TaskPool| {
            let mut previous = pool.stats();
            let mut taken = 0;
            while taken < min_snapshots || !all_parked(pool) {
                let stats = pool.stats();
                assert_eq!(stats.pool_id, previous.pool_id);
                assert!(stats.uptime_ns >= previous.uptime_ns);
                for (now, before) in stats.workers_detail.iter().zip(&previous.workers_detail) {
                    assert!(
                        now.parked_ns <= stats.uptime_ns,
                        "worker {} parked {} ns of {} ns uptime",
                        now.index,
                        now.parked_ns,
                        stats.uptime_ns
                    );
                    assert!(now.parked_ns >= before.parked_ns, "worker {}", now.index);
                    assert!(now.busy_ns <= stats.uptime_ns, "worker {}", now.index);
                }
                previous = stats;
                taken += 1;
            }
        };
        with_watchdog(Duration::from_secs(30), move || {
            for budget in budgets() {
                for _ in 0..rounds {
                    let pool = TaskPool::new(budget.clone());
                    // `thread::scope` lets the pollers borrow the pool, which
                    // is dropped once they are done.
                    thread::scope(|s| {
                        for _ in 0..3 {
                            s.spawn(|| poll(&pool));
                        }
                        poll(&pool);
                    });
                }
            }
        });
    }

    #[test]
    fn stats_describe_the_pool() {
        let pool = TaskPool::new(ThreadBudget::fixed(3));
        let other = TaskPool::new(ThreadBudget::single());
        let first = pool.stats();
        let second = pool.stats();

        assert_eq!(first.pool_id, second.pool_id);
        assert_ne!(first.pool_id, other.stats().pool_id);
        assert_eq!((first.threads, first.workers, first.reserved), (3, 2, 0));
        assert_eq!(first.available, pool.resolved().available);
        assert_eq!(first.source, BudgetSource::Explicit);
        assert!(second.uptime_ns >= first.uptime_ns);
        let indices: Vec<u32> = first.workers_detail.iter().map(|w| w.index).collect();
        assert_eq!(indices, [0, 1]);
    }

    #[test]
    fn from_resolved_keeps_the_source() {
        let resolved = ResolvedBudget {
            budget: ThreadBudget::fixed(2),
            available: 2,
            source: BudgetSource::Settings,
            env_warning: Some("kept".to_owned()),
        };
        let pool = TaskPool::from_resolved(resolved.clone());
        assert_eq!(pool.resolved(), &resolved);
        assert_eq!(pool.stats().source, BudgetSource::Settings);
    }
}
