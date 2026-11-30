//! Pool counters and the [`PoolStats`] snapshot that `TaskPool::stats`
//! returns.
//!
//! Each worker owns one slot of counters, and one more slot is shared by the
//! threads that are not workers. A slot is 64-byte aligned, so a thread bumping
//! its own counters never writes to a cache line another thread is bumping.
//! Counters are `Relaxed` atomics that only grow and are never reset. A
//! snapshot sums the slots without stopping the workers, so it is momentary,
//! not transactional. A new pool (for example after a thread budget change)
//! starts from zero with a new `pool_id`.
//!
//! Busy and parked time are measured per busy or idle period (two clock reads
//! each, never per job) with a [`PeriodClock`], which also counts the period
//! still in progress. Both are 0 on `wasm32`, which has no clock.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::budget::{BudgetSource, ResolvedBudget};

/// How a pool runs jobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PoolMode {
    /// Worker threads plus the calling thread.
    Threaded,
    /// No workers: jobs run on the calling thread (`threads == 1`, `wasm32`).
    Inline,
}

/// A snapshot of a pool's configuration and counters.
///
/// Counters only grow during one pool's life. Diff two snapshots only when
/// their `pool_id` is equal: a different id means a different pool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PoolStats {
    /// Threaded, or inline with no workers.
    pub mode: PoolMode,
    /// Process-unique id of this pool instance.
    pub pool_id: u32,
    /// Job runners, including the calling thread.
    pub threads: u32,
    /// Worker threads: `threads - 1`.
    pub workers: u32,
    /// Logical cores the budget left unclaimed.
    pub reserved: u32,
    /// Logical cores the OS reports.
    pub available: u32,
    /// The rule that chose the budget.
    pub source: BudgetSource,
    /// Nanoseconds since the pool was created.
    pub uptime_ns: u64,
    /// `scope` calls.
    pub scopes: u64,
    /// Jobs spawned.
    pub jobs_spawned: u64,
    /// Jobs run to completion (panicked ones included).
    pub jobs_executed: u64,
    /// Jobs taken from another worker's queue.
    pub jobs_stolen: u64,
    /// `parallel_for` and `par_chunks[_mut]` calls.
    pub parallel_fors: u64,
    /// Of those, calls that ran inline as one chunk.
    pub serial_fast_paths: u64,
    /// Job panics caught.
    pub panics_caught: u64,
    /// High-water mark of any one queue's length.
    pub max_queue_depth: u32,
    /// High-water mark of any thread's help depth (jobs it picked up while
    /// waiting on a scope, nested on its stack).
    pub max_help_depth: u32,
    /// One entry per worker, in index order.
    pub workers_detail: Vec<WorkerStats>,
}

/// One worker's counters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerStats {
    /// `N` in the thread name `exitium-worker-N`.
    pub index: u32,
    /// Jobs this worker ran.
    pub jobs_executed: u64,
    /// Jobs this worker took from another worker's queue.
    pub steals: u64,
    /// Nanoseconds spent running jobs.
    pub busy_ns: u64,
    /// Nanoseconds spent parked, waiting for work.
    pub parked_ns: u64,
}

impl PoolStats {
    /// Builds a snapshot from a pool's budget and counter slots. The last slot
    /// is the shared one for threads that are not workers.
    ///
    /// `clock` is `platform::now_ns` in a pool. Each [`PeriodClock::read`]
    /// calls it after loading its clock, and `uptime_ns` is computed from a
    /// final call, so no period read here can exceed `uptime_ns`.
    pub(crate) fn collect(
        pool_id: u32,
        resolved: &ResolvedBudget,
        born_ns: u64,
        slots: &[ThreadCounters],
        clock: impl Fn() -> u64,
    ) -> Self {
        let budget = &resolved.budget;
        let workers = budget.workers();
        let sum = |field: fn(&ThreadCounters) -> &AtomicU64| -> u64 {
            slots.iter().map(|slot| load(field(slot))).sum()
        };
        let max = |field: fn(&ThreadCounters) -> &AtomicU32| -> u32 {
            slots
                .iter()
                .map(|slot| field(slot).load(Ordering::Relaxed))
                .max()
                .unwrap_or(0)
        };
        let workers_detail = slots
            .iter()
            .take(workers as usize)
            .zip(0..)
            .map(|(slot, index)| WorkerStats {
                index,
                jobs_executed: load(&slot.jobs_executed),
                steals: load(&slot.steals),
                busy_ns: slot.busy.read(&clock),
                parked_ns: slot.parked.read(&clock),
            })
            .collect();
        Self {
            mode: if workers == 0 {
                PoolMode::Inline
            } else {
                PoolMode::Threaded
            },
            pool_id,
            threads: budget.threads(),
            workers,
            reserved: budget.reserved(),
            available: resolved.available,
            source: resolved.source,
            scopes: sum(|c| &c.scopes),
            jobs_spawned: sum(|c| &c.jobs_spawned),
            jobs_executed: sum(|c| &c.jobs_executed),
            jobs_stolen: sum(|c| &c.steals),
            parallel_fors: sum(|c| &c.parallel_fors),
            serial_fast_paths: sum(|c| &c.serial_fast_paths),
            panics_caught: sum(|c| &c.panics_caught),
            max_queue_depth: max(|c| &c.max_queue_depth),
            max_help_depth: max(|c| &c.max_help_depth),
            workers_detail,
            // Last, so it is at least as late as every clock read above.
            uptime_ns: clock().saturating_sub(born_ns),
        }
    }
}

fn load(counter: &AtomicU64) -> u64 {
    counter.load(Ordering::Relaxed)
}

/// One thread's counters, aligned so no other slot shares its cache lines.
#[repr(align(64))]
#[derive(Default)]
pub(crate) struct ThreadCounters {
    pub(crate) scopes: AtomicU64,
    pub(crate) jobs_spawned: AtomicU64,
    pub(crate) jobs_executed: AtomicU64,
    pub(crate) steals: AtomicU64,
    pub(crate) parallel_fors: AtomicU64,
    pub(crate) serial_fast_paths: AtomicU64,
    pub(crate) panics_caught: AtomicU64,
    pub(crate) busy: PeriodClock,
    pub(crate) parked: PeriodClock,
    pub(crate) max_queue_depth: AtomicU32,
    pub(crate) max_help_depth: AtomicU32,
}

/// Total nanoseconds one thread spent in one state (busy, or parked),
/// readable from any thread, including the period still in progress.
///
/// Only the owning thread calls [`start`](Self::start) and
/// [`stop`](Self::stop), in turn. `value` holds either `total` (no period in
/// progress) or `ACTIVE | (total - started_at)`, wrapping in the low 63 bits.
/// A reader adds its current time to the second form to get the running
/// total, so one load gives a consistent total and start time: it can never
/// mix the total of one period with the start of another. 2^63 ns is about
/// 292 years, so the wrap never loses time.
///
/// A reading taken while the owner ends a period may run a few nanoseconds
/// ahead of the final total (the reader's clock passed the owner's before the
/// owner stored it). Snapshots are momentary, so that is accepted.
#[derive(Default)]
pub(crate) struct PeriodClock {
    value: AtomicU64,
    /// Start of the latest period. Only used to keep a reader whose clock is
    /// behind it from wrapping (see [`read`](Self::read)).
    started_at: AtomicU64,
}

const ACTIVE: u64 = 1 << 63;
const LOW_BITS: u64 = ACTIVE - 1;

impl PeriodClock {
    /// Starts a period at `now_ns`. Owning thread only.
    pub(crate) fn start(&self, now_ns: u64) {
        let total = self.value.load(Ordering::Relaxed);
        debug_assert_eq!(total & ACTIVE, 0, "PeriodClock started twice");
        self.started_at.store(now_ns, Ordering::Relaxed);
        self.value.store(
            ACTIVE | (total.wrapping_sub(now_ns) & LOW_BITS),
            Ordering::Release,
        );
    }

    /// Ends the period in progress at `now_ns`. Owning thread only.
    pub(crate) fn stop(&self, now_ns: u64) {
        let value = self.value.load(Ordering::Relaxed);
        debug_assert_ne!(value & ACTIVE, 0, "PeriodClock stopped while idle");
        self.value
            .store(value.wrapping_add(now_ns) & LOW_BITS, Ordering::Release);
    }

    /// The total so far, counting a period in progress up to the time `clock`
    /// returns.
    ///
    /// `clock` is called only after the `Acquire` load of `value`, which
    /// happens after the owner's clock read in `start`, so a monotonic clock
    /// cannot return a time before the period started. A caller that read the
    /// time first could pass such a time, and the sum would wrap to about
    /// 2^63. A time before the start is still clamped to the start, so a clock
    /// that runs behind counts the period as just begun.
    pub(crate) fn read(&self, clock: impl FnOnce() -> u64) -> u64 {
        let value = self.value.load(Ordering::Acquire);
        if value & ACTIVE == 0 {
            return value;
        }
        let now = clock().max(self.started_at.load(Ordering::Relaxed));
        value.wrapping_add(now) & LOW_BITS
    }

    /// Whether a period is in progress.
    #[cfg(test)]
    pub(crate) fn is_active(&self) -> bool {
        self.value.load(Ordering::Acquire) & ACTIVE != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::budget::ThreadBudget;

    #[test]
    fn counter_slot_fills_whole_cache_lines() {
        assert_eq!(std::mem::align_of::<ThreadCounters>(), 64);
        assert_eq!(std::mem::size_of::<ThreadCounters>() % 64, 0);
    }

    #[test]
    fn period_clock_accumulates_periods() {
        let clock = PeriodClock::default();
        assert_eq!(clock.read(|| 1_000), 0);
        assert!(!clock.is_active());
        clock.start(1_000);
        assert!(clock.is_active());
        assert_eq!(clock.read(|| 1_000), 0);
        assert_eq!(clock.read(|| 1_250), 250);
        clock.stop(1_500);
        assert!(!clock.is_active());
        assert_eq!(clock.read(|| 9_000), 500);
        clock.start(10_000);
        assert_eq!(clock.read(|| 10_100), 600);
        clock.stop(10_300);
        assert_eq!(clock.read(|| 20_000), 800);
    }

    #[test]
    fn period_clock_clamps_a_clock_behind_the_start() {
        // Round 1 bug: a time taken before the owner's `start` wrapped the sum
        // to about 2^63. Now it counts the period as just begun.
        let clock = PeriodClock::default();
        clock.start(1_000);
        assert_eq!(clock.read(|| 990), 0);
        clock.stop(1_400);
        clock.start(10_000);
        assert_eq!(clock.read(|| 9_000), 400);
        assert_eq!(clock.read(|| 0), 400);
        assert_eq!(clock.read(|| 10_050), 450);
    }

    #[test]
    fn period_clock_handles_a_start_time_above_the_total() {
        // started_at > total makes the stored difference wrap; the sum must
        // still come out exact.
        let clock = PeriodClock::default();
        clock.start(u64::MAX >> 2);
        clock.stop((u64::MAX >> 2) + 7);
        clock.start(u64::MAX >> 1);
        assert_eq!(clock.read(|| (u64::MAX >> 1) + 3), 10);
    }

    #[test]
    fn collect_reports_every_counter_from_its_own_field() {
        let resolved = ResolvedBudget::explicit(ThreadBudget::fixed(3));
        let slots: Vec<ThreadCounters> = (0..3).map(|_| ThreadCounters::default()).collect();
        // A distinct power of ten per field and 1, 2, 3 per slot, so a sum
        // read from the wrong field or slot cannot match.
        for (k, slot) in (1..).zip(&slots) {
            slot.scopes.store(k, Ordering::Relaxed);
            slot.jobs_spawned.store(10 * k, Ordering::Relaxed);
            slot.jobs_executed.store(100 * k, Ordering::Relaxed);
            slot.steals.store(1_000 * k, Ordering::Relaxed);
            slot.parallel_fors.store(10_000 * k, Ordering::Relaxed);
            slot.serial_fast_paths.store(100_000 * k, Ordering::Relaxed);
            slot.panics_caught.store(1_000_000 * k, Ordering::Relaxed);
        }
        // Different slots hold the maximum of the two high-water marks.
        for (slot, (queue, help)) in slots.iter().zip([(4, 9), (7, 2), (5, 3)]) {
            slot.max_queue_depth.store(queue, Ordering::Relaxed);
            slot.max_help_depth.store(help, Ordering::Relaxed);
        }
        slots[0].busy.start(0);
        slots[0].busy.stop(5);
        slots[0].parked.start(5);
        slots[0].parked.stop(55);
        slots[1].busy.start(10);
        slots[1].busy.stop(17);
        slots[1].parked.start(100); // still parked: counted up to the clock
        slots[2].busy.start(0); // the shared slot is not a worker
        slots[2].busy.stop(9);

        let stats = PoolStats::collect(7, &resolved, 40, &slots, || 160);
        assert_eq!(stats.mode, PoolMode::Threaded);
        assert_eq!(stats.pool_id, 7);
        assert_eq!((stats.threads, stats.workers, stats.reserved), (3, 2, 0));
        assert_eq!(stats.available, resolved.available);
        assert_eq!(stats.source, BudgetSource::Explicit);
        assert_eq!(stats.uptime_ns, 120);
        assert_eq!(stats.scopes, 6);
        assert_eq!(stats.jobs_spawned, 60);
        assert_eq!(stats.jobs_executed, 600);
        assert_eq!(stats.jobs_stolen, 6_000);
        assert_eq!(stats.parallel_fors, 60_000);
        assert_eq!(stats.serial_fast_paths, 600_000);
        assert_eq!(stats.panics_caught, 6_000_000);
        assert_eq!(stats.max_queue_depth, 7);
        assert_eq!(stats.max_help_depth, 9);
        assert_eq!(
            stats.workers_detail,
            [
                WorkerStats {
                    index: 0,
                    jobs_executed: 100,
                    steals: 1_000,
                    busy_ns: 5,
                    parked_ns: 50,
                },
                WorkerStats {
                    index: 1,
                    jobs_executed: 200,
                    steals: 2_000,
                    busy_ns: 7,
                    parked_ns: 60,
                },
            ]
        );
    }

    #[test]
    fn single_thread_snapshot_is_inline() {
        let resolved = ResolvedBudget::explicit(ThreadBudget::single());
        let slots = [ThreadCounters::default()];
        let stats = PoolStats::collect(1, &resolved, 0, &slots, || 0);
        assert_eq!(stats.mode, PoolMode::Inline);
        assert_eq!(stats.workers, 0);
        assert!(stats.workers_detail.is_empty());
    }
}
