//! [`ThreadBudget`]: how many threads the engine may run jobs on.
//!
//! `threads` counts every thread that runs jobs, **including the calling
//! thread**, which helps while it waits. A budget of 4 is the main thread plus
//! three workers; a budget of 1 has no workers and runs jobs inline.
//!
//! # Resolution
//!
//! [`ThreadBudget::resolve`] picks the budget by the first rule that applies:
//!
//! 1. **Platform:** `wasm32` has no threads, so the budget is 1 and
//!    `EXITIUM_THREADS` is not read ([`BudgetSource::Platform`]).
//! 2. **`EXITIUM_THREADS=N`:** a whole number from 1 to [`MAX_THREADS`],
//!    surrounding whitespace allowed, used as-is even above the core count
//!    (tests and benches oversubscribe on purpose). Any other value is ignored,
//!    [`ResolvedBudget::env_warning`] says why, and resolution falls through.
//! 3. **Settings:** [`ThreadSettings::threads`], clamped to
//!    `1..=MAX_THREADS`.
//! 4. **Detection:** the logical core count minus a reserve for render, audio,
//!    I/O and the OS: 0 up to 4 cores, 1 up to 8, else 2, unless
//!    [`ThreadSettings::reserved`] sets it. A 4-core min-spec machine keeps all
//!    four threads.
//!
//! This crate does not log the warning; the facade reports it at startup.

use std::fmt;

use crate::platform;

/// The largest thread budget any rule produces.
pub const MAX_THREADS: u32 = 128;

/// The thread count of the min-spec machine (4 cores).
const MIN_SPEC_THREADS: u32 = 4;

/// The environment variable that overrides the thread budget.
const ENV_VAR: &str = "EXITIUM_THREADS";

/// How many threads the engine may run jobs on. Immutable once a pool is
/// built.
///
/// Every constructor clamps `threads` to `1..=MAX_THREADS`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadBudget {
    /// Concurrent job runners, including the calling thread.
    threads: u32,
    /// Logical cores deliberately left unclaimed.
    reserved: u32,
}

impl ThreadBudget {
    /// One thread: no workers, jobs run inline on the caller (wasm, tests).
    pub const fn single() -> Self {
        Self::fixed(1)
    }

    /// The 4-thread min-spec profile (main thread plus three workers),
    /// independent of the machine. It is how a bigger machine reproduces a
    /// min-spec run; it is not the default.
    pub const fn min_spec() -> Self {
        Self::fixed(MIN_SPEC_THREADS)
    }

    /// Exactly `threads` threads, clamped to `1..=MAX_THREADS`.
    pub const fn fixed(threads: u32) -> Self {
        Self {
            threads: clamp_threads(threads),
            reserved: 0,
        }
    }

    /// Resolves the budget from `EXITIUM_THREADS` and core detection, with no
    /// project settings.
    pub fn detect() -> ResolvedBudget {
        Self::resolve(ThreadSettings::default())
    }

    /// Resolves the budget from the platform, `EXITIUM_THREADS`, `settings`
    /// and core detection, in that order (see the module docs).
    pub fn resolve(settings: ThreadSettings) -> ResolvedBudget {
        let available = platform::available_threads();
        if !platform::HAS_THREADS {
            return ResolvedBudget::platform_single(available);
        }
        // A value that is not valid Unicode becomes replacement characters,
        // which fail to parse and produce the usual warning.
        let env = std::env::var_os(ENV_VAR).map(|raw| raw.to_string_lossy().into_owned());
        resolve_with(env.as_deref(), settings, available)
    }

    /// Concurrent job runners, including the calling thread. At least 1.
    pub const fn threads(&self) -> u32 {
        self.threads
    }

    /// Worker threads a pool spawns: `threads() - 1`. 0 means inline.
    pub const fn workers(&self) -> u32 {
        self.threads - 1
    }

    /// Logical cores the default detection left unclaimed. 0 when the thread
    /// count was given explicitly (environment, settings, or a constructor).
    pub const fn reserved(&self) -> u32 {
        self.reserved
    }
}

/// The thread budget part of project settings. `None` means automatic.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThreadSettings {
    /// Thread count, including the main thread. Clamped to
    /// `1..=MAX_THREADS`.
    pub threads: Option<u32>,
    /// Logical cores to leave unclaimed when `threads` is `None`. Replaces
    /// the default reserve.
    pub reserved: Option<u32>,
}

/// A [`ThreadBudget`] and how it was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedBudget {
    /// The budget a pool is built with.
    pub budget: ThreadBudget,
    /// Logical cores the OS reports (1 on `wasm32`).
    pub available: u32,
    /// The rule that chose `budget`.
    pub source: BudgetSource,
    /// Set when `EXITIUM_THREADS` was present but invalid, and so ignored.
    pub env_warning: Option<String>,
}

impl ResolvedBudget {
    /// A budget given directly to `TaskPool::new` (tests, benches).
    pub(crate) fn explicit(budget: ThreadBudget) -> Self {
        Self {
            budget,
            available: platform::available_threads(),
            source: BudgetSource::Explicit,
            env_warning: None,
        }
    }

    /// The only budget a target without threads can run.
    fn platform_single(available: u32) -> Self {
        Self {
            budget: ThreadBudget::single(),
            available,
            source: BudgetSource::Platform,
            env_warning: None,
        }
    }

    /// Forces one thread on a target without threads, so a pool never tries to
    /// spawn a worker there. Budgets of one thread are kept as they are.
    pub(crate) fn fit_platform(self, has_threads: bool) -> Self {
        if has_threads || self.budget.threads == 1 {
            self
        } else {
            Self::platform_single(self.available)
        }
    }
}

/// The rule that chose a [`ThreadBudget`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BudgetSource {
    /// `EXITIUM_THREADS`.
    Env,
    /// [`ThreadSettings::threads`].
    Settings,
    /// Logical core count minus the reserve.
    Detected,
    /// The target has no threads (`wasm32`): forced to 1.
    Platform,
    /// Passed directly to `TaskPool::new` (tests, benches).
    Explicit,
}

impl fmt::Display for BudgetSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Env => "EXITIUM_THREADS",
            Self::Settings => "settings",
            Self::Detected => "detected",
            Self::Platform => "platform",
            Self::Explicit => "explicit",
        })
    }
}

/// Resolution rules 2 to 4 (module docs) as a pure function, so tests never
/// have to set the process environment (`std::env::set_var` is `unsafe` in
/// edition 2024).
fn resolve_with(env: Option<&str>, settings: ThreadSettings, available: u32) -> ResolvedBudget {
    let available = available.max(1);
    let mut env_warning = None;
    if let Some(raw) = env {
        match parse_env_threads(raw) {
            Ok(threads) => {
                return ResolvedBudget {
                    budget: ThreadBudget::fixed(threads),
                    available,
                    source: BudgetSource::Env,
                    env_warning: None,
                };
            }
            Err(warning) => env_warning = Some(warning),
        }
    }
    let (budget, source) = match settings.threads {
        Some(threads) => (ThreadBudget::fixed(threads), BudgetSource::Settings),
        None => {
            let reserved = settings
                .reserved
                .unwrap_or_else(|| default_reserve(available));
            let budget = ThreadBudget {
                threads: clamp_threads(available.saturating_sub(reserved)),
                reserved,
            };
            (budget, BudgetSource::Detected)
        }
    };
    ResolvedBudget {
        budget,
        available,
        source,
        env_warning,
    }
}

/// Parses an `EXITIUM_THREADS` value, or explains why it is ignored.
fn parse_env_threads(raw: &str) -> Result<u32, String> {
    let value = raw.trim();
    let threads = if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        // Only overflow can fail here; it is out of range like any big value.
        value.parse::<u32>().ok()
    } else {
        None
    };
    match threads {
        Some(threads) if (1..=MAX_THREADS).contains(&threads) => Ok(threads),
        _ => Err(format!(
            "{ENV_VAR}={raw:?} ignored: expected a whole number from 1 to {MAX_THREADS}"
        )),
    }
}

/// Cores left for render submission, audio, I/O and the OS.
const fn default_reserve(available: u32) -> u32 {
    match available {
        0..=4 => 0,
        5..=8 => 1,
        _ => 2,
    }
}

const fn clamp_threads(threads: u32) -> u32 {
    if threads == 0 {
        1
    } else if threads > MAX_THREADS {
        MAX_THREADS
    } else {
        threads
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENVS: [Option<&str>; 9] = [
        None,
        Some("4"),
        Some(" 4 "),
        Some("0"),
        Some("-1"),
        Some("abc"),
        Some(""),
        Some("129"),
        Some("9999999999999"),
    ];

    const SETTINGS: [ThreadSettings; 4] = [
        ThreadSettings {
            threads: None,
            reserved: None,
        },
        ThreadSettings {
            threads: Some(6),
            reserved: None,
        },
        ThreadSettings {
            threads: None,
            reserved: Some(3),
        },
        ThreadSettings {
            threads: Some(200),
            reserved: Some(1),
        },
    ];

    const AVAILABLE: [u32; 8] = [1, 2, 4, 6, 8, 12, 16, 64];

    /// The spec's default detection table: (available, reserved, threads).
    const DETECTION_TABLE: [(u32, u32, u32); 8] = [
        (1, 0, 1),
        (2, 0, 2),
        (4, 0, 4),
        (6, 1, 5),
        (8, 1, 7),
        (12, 2, 10),
        (16, 2, 14),
        (64, 2, 62),
    ];

    fn detected(available: u32) -> (u32, u32) {
        let (_, reserved, threads) = DETECTION_TABLE
            .iter()
            .find(|(a, _, _)| *a == available)
            .expect("every tested core count is in the table");
        (*reserved, *threads)
    }

    #[test]
    fn resolution_matrix() {
        for env in ENVS {
            for settings in SETTINGS {
                for available in AVAILABLE {
                    let got = resolve_with(env, settings, available);
                    let case = format!("env {env:?}, {settings:?}, {available} cores");
                    let valid_env = matches!(env, Some("4" | " 4 "));

                    assert_eq!(got.available, available, "{case}");
                    assert_eq!(
                        got.env_warning.is_some(),
                        env.is_some() && !valid_env,
                        "warning exactly for invalid values: {case}"
                    );
                    if let Some(warning) = &got.env_warning {
                        assert!(warning.contains(ENV_VAR), "{case}: {warning}");
                        assert!(warning.contains("1 to 128"), "{case}: {warning}");
                    }

                    let (source, threads, reserved) = if valid_env {
                        (BudgetSource::Env, 4, 0)
                    } else if let Some(threads) = settings.threads {
                        (BudgetSource::Settings, threads.min(MAX_THREADS), 0)
                    } else if let Some(reserved) = settings.reserved {
                        (
                            BudgetSource::Detected,
                            available.saturating_sub(reserved).max(1),
                            reserved,
                        )
                    } else {
                        let (reserved, threads) = detected(available);
                        (BudgetSource::Detected, threads, reserved)
                    };
                    assert_eq!(got.source, source, "{case}");
                    assert_eq!(got.budget.threads(), threads, "{case}");
                    assert_eq!(got.budget.reserved(), reserved, "{case}");
                }
            }
        }
    }

    #[test]
    fn env_bounds() {
        assert_eq!(parse_env_threads("1"), Ok(1));
        assert_eq!(parse_env_threads("128"), Ok(128));
        assert_eq!(parse_env_threads("\t8\n"), Ok(8));
        // Leading zeros are still a decimal number.
        assert_eq!(parse_env_threads("004"), Ok(4));
        // Only ASCII digits count: Arabic-Indic and fullwidth four are not 4.
        let non_ascii_digits = ["\u{664}", "\u{ff14}"];
        for invalid in ["0", "000", "129", "+4", "4.0", "4 4", "0x4", "\u{fffd}"]
            .into_iter()
            .chain(non_ascii_digits)
        {
            let warning = parse_env_threads(invalid).expect_err(invalid);
            assert!(warning.contains(&format!("{invalid:?}")), "{warning}");
        }
    }

    #[test]
    fn invalid_env_falls_back_with_a_warning() {
        let got = resolve_with(Some("lots"), ThreadSettings::default(), 8);
        assert_eq!(got.source, BudgetSource::Detected);
        assert_eq!(
            got.budget,
            ThreadBudget {
                threads: 7,
                reserved: 1
            }
        );
        assert_eq!(
            got.env_warning.as_deref(),
            Some("EXITIUM_THREADS=\"lots\" ignored: expected a whole number from 1 to 128")
        );
    }

    #[test]
    fn detection_clamps_to_max_threads() {
        let got = resolve_with(None, ThreadSettings::default(), 512);
        assert_eq!(got.budget.threads(), MAX_THREADS);
        assert_eq!(got.budget.reserved(), 2);
        assert_eq!(
            resolve_with(None, ThreadSettings::default(), 0).available,
            1
        );
    }

    #[test]
    fn settings_clamp() {
        let threads = |n| {
            let settings = ThreadSettings {
                threads: Some(n),
                reserved: None,
            };
            resolve_with(None, settings, 8).budget.threads()
        };
        // The boundaries of the clamp itself are in `constructors`.
        assert_eq!(threads(0), 1);
        assert_eq!(threads(500), 128);
    }

    #[test]
    fn constructors() {
        assert_eq!(ThreadBudget::single().threads(), 1);
        assert_eq!(ThreadBudget::single().workers(), 0);
        assert_eq!(ThreadBudget::min_spec().threads(), 4);
        assert_eq!(ThreadBudget::min_spec().workers(), 3);
        assert_eq!(ThreadBudget::fixed(0), ThreadBudget::single());
        assert_eq!(ThreadBudget::fixed(1), ThreadBudget::single());
        assert_eq!(ThreadBudget::fixed(128).threads(), MAX_THREADS);
        assert_eq!(ThreadBudget::fixed(129).threads(), MAX_THREADS);
        assert_eq!(ThreadBudget::fixed(u32::MAX).threads(), MAX_THREADS);
        assert_eq!(ThreadBudget::fixed(6).reserved(), 0);
    }

    #[test]
    fn budget_source_display() {
        let sources = [
            BudgetSource::Env,
            BudgetSource::Settings,
            BudgetSource::Detected,
            BudgetSource::Platform,
            BudgetSource::Explicit,
        ];
        let names: Vec<String> = sources.iter().map(ToString::to_string).collect();
        assert_eq!(
            names,
            [
                "EXITIUM_THREADS",
                "settings",
                "detected",
                "platform",
                "explicit"
            ]
        );
    }

    #[test]
    fn platform_without_threads_resolves_to_one() {
        let got = ResolvedBudget::platform_single(1);
        assert_eq!(got.budget, ThreadBudget::single());
        assert_eq!(got.source, BudgetSource::Platform);
        assert_eq!(got.env_warning, None);

        let forced = ResolvedBudget::explicit(ThreadBudget::min_spec()).fit_platform(false);
        assert_eq!(forced.budget, ThreadBudget::single());
        assert_eq!(forced.source, BudgetSource::Platform);

        let kept = ResolvedBudget::explicit(ThreadBudget::single()).fit_platform(false);
        assert_eq!(kept.source, BudgetSource::Explicit);
        let native = ResolvedBudget::explicit(ThreadBudget::min_spec()).fit_platform(true);
        assert_eq!(native.budget, ThreadBudget::min_spec());
        assert_eq!(native.source, BudgetSource::Explicit);
    }

    #[test]
    fn detect_is_in_range() {
        // The test environment may set EXITIUM_THREADS, so only the bounds
        // hold for every run.
        let got = ThreadBudget::detect();
        assert!((1..=MAX_THREADS).contains(&got.budget.threads()));
        assert!(got.available >= 1);
    }
}
