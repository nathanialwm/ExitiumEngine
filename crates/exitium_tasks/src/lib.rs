//! Job system: one pool of worker threads and the thread budget that sizes it.
//!
//! This crate provides job primitives only. System ordering, access-conflict
//! batching and the tick loop belong to the ECS scheduler and `exitium_app`,
//! which run on top of it. Design: `docs/specs/tasks-job-system.md`.
//!
//! - [`ThreadBudget`] decides how many threads the engine may use: all logical
//!   cores minus a small reserve by default, the 4-thread min-spec profile, or
//!   an `EXITIUM_THREADS` override. The count includes the calling thread.
//! - [`TaskPool`] owns `threads - 1` worker threads named `exitium-worker-N`
//!   and stops and joins them when dropped. With one thread it has no workers
//!   and runs jobs inline, which is also how it runs on `wasm32`.
//! - [`PoolStats`] is a lock-free snapshot of the pool's counters.
//!
//! Scoped jobs (`scope`, `spawn`) arrive in #27, and `parallel_for`,
//! `par_chunks[_mut]` and `join` in #28.

mod budget;
mod platform;
mod pool;
mod stats;

pub use budget::{BudgetSource, MAX_THREADS, ResolvedBudget, ThreadBudget, ThreadSettings};
pub use pool::TaskPool;
pub use stats::{PoolMode, PoolStats, WorkerStats};
