//! The Tracy backend: the `tracy` feature, native targets only.
//!
//! [`init_tracy`] installs a global `tracing` subscriber with one layer,
//! `tracing_tracy::TracyLayer`, which sends every span to Tracy as a zone.
//! [`crate::mark_frame`] calls [`frame_mark`] to end a Tracy frame. How to
//! attach the viewer, and what a `tracy` build does at run time, are in the
//! crate docs ("The `tracy` feature").

use std::error::Error;
use std::fmt;

use tracing::subscriber::SetGlobalDefaultError;
use tracing_subscriber::fmt::format::DefaultFields;
use tracing_subscriber::layer::SubscriberExt;
use tracing_tracy::TracyLayer;
use tracing_tracy::client::Client;

/// Installs the global `tracing` subscriber that sends spans to Tracy.
///
/// Call it once, at the start of `main` before any span is created. Each
/// [`crate::profile_scope!`] then becomes a Tracy zone named after the span,
/// on the row of the thread that entered it. The span's fields are the zone's
/// text, so different field values do not split a span into separate zones.
/// The crate docs ("The `tracy` feature") explain how to attach the viewer.
///
/// # Errors
///
/// Returns [`InitError`] when the process already has a global `tracing`
/// subscriber, for example from an earlier call. The existing subscriber is
/// left in place.
///
/// ```no_run
/// fn main() -> Result<(), exitium_profiler::InitError> {
///     exitium_profiler::init_tracy()?;
///     loop {
///         {
///             exitium_profiler::profile_scope!("my_game::frame");
///             // ... update and render ...
///         }
///         exitium_profiler::mark_frame();
///     }
/// }
/// ```
pub fn init_tracy() -> Result<(), InitError> {
    let subscriber = tracing_subscriber::registry().with(TracyLayer::new(ZoneConfig::default()));
    tracing::subscriber::set_global_default(subscriber).map_err(InitError)
}

/// [`init_tracy`] failed: a global `tracing` subscriber was already set.
#[derive(Debug)]
pub struct InitError(SetGlobalDefaultError);

impl fmt::Display for InitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Tracy was not installed: the process already has a global tracing subscriber")
    }
}

impl Error for InitError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        Some(&self.0)
    }
}

/// Emits a Tracy frame mark, if Tracy's client is running.
pub(crate) fn frame_mark() {
    if let Some(client) = Client::running() {
        client.frame_mark();
    }
}

/// The `TracyLayer` settings: the defaults (no call stacks), except that span
/// fields become the zone's text instead of part of its name.
///
/// With fields in the name, one span entered with `len = 10` and with
/// `len = 11` would be two zones. With them in the text, a zone is named
/// after its span alone, as the crate's naming convention asks (one profiler
/// row per span, not per value). The viewer's "Find zone" window can still
/// group a zone's calls by their text.
#[derive(Default)]
struct ZoneConfig {
    // `tracing-tracy` requires a `tracing-subscriber` field formatter, so it
    // always enables `tracing-subscriber`'s `fmt` feature, which holds this.
    fields: DefaultFields,
}

impl tracing_tracy::Config for ZoneConfig {
    type Formatter = DefaultFields;

    fn formatter(&self) -> &Self::Formatter {
        &self.fields
    }

    fn format_fields_in_zone_name(&self) -> bool {
        false
    }
}
