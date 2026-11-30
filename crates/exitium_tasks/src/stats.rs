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
    pub(crate) fn collect(
        pool_id: u32,
        resolved: &ResolvedBudget,
        uptime_ns: u64,
        slots: &[ThreadCounters],
        now_ns: u64,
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
                busy_ns: slot.busy.read(now_ns),
                parked_ns: slot.parked.read(now_ns),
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
            uptime_ns,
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
/// [`stop`](Self::stop), in turn. The one atomic holds either `total` (no
/// period in progress) or `ACTIVE | (total - started_at)`, wrapping in the low
/// 63 bits. A reader adds `now` to the second form to get the running total,
/// so it needs one load and can never mix the total of one period with the
/// start time of another. 2^63 ns is about 292 years, so the wrap never
/// loses time.
#[derive(Default)]
pub(crate) struct PeriodClock(AtomicU64);

const ACTIVE: u64 = 1 << 63;
const LOW_BITS: u64 = ACTIVE - 1;

impl PeriodClock {
    /// Starts a period at `now_ns`. Owning thread only.
    pub(crate) fn start(&self, now_ns: u64) {
        let total = self.0.load(Ordering::Relaxed);
        debug_assert_eq!(total & ACTIVE, 0, "PeriodClock started twice");
        self.0.store(
            ACTIVE | (total.wrapping_sub(now_ns) & LOW_BITS),
            Ordering::Release,
        );
    }

    /// Ends the period in progress at `now_ns`. Owning thread only.
    pub(crate) fn stop(&self, now_ns: u64) {
        let value = self.0.load(Ordering::Relaxed);
        debug_assert_ne!(value & ACTIVE, 0, "PeriodClock stopped while idle");
        self.0
            .store(value.wrapping_add(now_ns) & LOW_BITS, Ordering::Release);
    }

    /// The total so far, counting a period in progress up to `now_ns`. Take
    /// `now_ns` after this call starts, never before: the `Acquire` load
    /// orders it after the owner's clock read in `start`.
    pub(crate) fn read(&self, now_ns: u64) -> u64 {
        let value = self.0.load(Ordering::Acquire);
        if value & ACTIVE == 0 {
            value
        } else {
            value.wrapping_add(now_ns) & LOW_BITS
        }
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
        assert_eq!(clock.read(1_000), 0);
        clock.start(1_000);
        assert_eq!(clock.read(1_000), 0);
        assert_eq!(clock.read(1_250), 250);
        clock.stop(1_500);
        assert_eq!(clock.read(9_000), 500);
        clock.start(10_000);
        assert_eq!(clock.read(10_100), 600);
        clock.stop(10_300);
        assert_eq!(clock.read(20_000), 800);
    }

    #[test]
    fn period_clock_handles_a_start_time_above_the_total() {
        // started_at > total makes the stored difference wrap; the sum must
        // still come out exact.
        let clock = PeriodClock::default();
        clock.start(u64::MAX >> 2);
        clock.stop((u64::MAX >> 2) + 7);
        clock.start(u64::MAX >> 1);
        assert_eq!(clock.read((u64::MAX >> 1) + 3), 10);
    }

    #[test]
    fn collect_sums_slots_and_lists_workers() {
        let resolved = ResolvedBudget::explicit(ThreadBudget::fixed(3));
        let slots: Vec<ThreadCounters> = (0..3).map(|_| ThreadCounters::default()).collect();
        for (i, slot) in (1..).zip(&slots) {
            slot.jobs_executed.store(i, Ordering::Relaxed);
            slot.steals.store(10 * i, Ordering::Relaxed);
            slot.max_queue_depth.store(i as u32, Ordering::Relaxed);
        }
        slots[1].parked.start(100);

        let stats = PoolStats::collect(7, &resolved, 50, &slots, 160);
        assert_eq!(stats.mode, PoolMode::Threaded);
        assert_eq!(stats.pool_id, 7);
        assert_eq!((stats.threads, stats.workers), (3, 2));
        assert_eq!(stats.source, BudgetSource::Explicit);
        assert_eq!(stats.uptime_ns, 50);
        assert_eq!(stats.jobs_executed, 1 + 2 + 3);
        assert_eq!(stats.jobs_stolen, 10 + 20 + 30);
        assert_eq!(stats.max_queue_depth, 3);
        assert_eq!(stats.max_help_depth, 0);
        // The shared slot (index 2) is summed but is not a worker.
        let indices: Vec<u32> = stats.workers_detail.iter().map(|w| w.index).collect();
        assert_eq!(indices, [0, 1]);
        assert_eq!(stats.workers_detail[1].parked_ns, 60);
        assert_eq!(stats.workers_detail[0].parked_ns, 0);
    }

    #[test]
    fn single_thread_snapshot_is_inline() {
        let resolved = ResolvedBudget::explicit(ThreadBudget::single());
        let slots = [ThreadCounters::default()];
        let stats = PoolStats::collect(1, &resolved, 0, &slots, 0);
        assert_eq!(stats.mode, PoolMode::Inline);
        assert_eq!(stats.workers, 0);
        assert!(stats.workers_detail.is_empty());
    }
}
