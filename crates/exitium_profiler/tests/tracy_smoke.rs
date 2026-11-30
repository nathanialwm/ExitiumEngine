//! Manual check that spans, fields and frames reach the Tracy viewer.
//!
//! Ignored, so CI never runs it: it needs a person and a viewer. To run it:
//!
//! 1. Start the Tracy viewer v0.15.0 (crate docs, "The `tracy` feature").
//! 2. Run
//!    `cargo test -p exitium_profiler --features tracy --test tracy_smoke -- --ignored --nocapture`.
//! 3. Within 60 s, click *Connect* on the test's entry in the viewer.
//!
//! The viewer should then show:
//!
//! - About 120 frames in the frame graph at the top, one per `mark_frame`.
//! - On the main thread's row, each frame as a `exitium_profiler::smoke::frame`
//!   zone holding an `update` zone and a `render` zone.
//! - A second row named after the `exitium-worker-0` thread (the name the task
//!   pool gives its workers), with `exitium_profiler::smoke::job` zones. On
//!   Linux the OS keeps 15 bytes of a thread name, so it reads
//!   `exitium-worker-`.
//! - One `exitium_profiler::smoke::fields` zone in the statistics, not one per
//!   value: its calls carry the zone text `len=10` or `len=11`.

#![cfg(all(feature = "tracy", not(target_arch = "wasm32")))]

use std::thread;
use std::time::{Duration, Instant};

use exitium_profiler::{init_tracy, mark_frame, profile_scope};
use tracing_tracy::client::Client;

const FRAMES: u32 = 120;

#[test]
#[ignore = "manual: needs a person and a Tracy viewer, see the file docs"]
fn zones_fields_and_frames_reach_the_viewer() {
    init_tracy().expect("nothing else in this test binary sets a subscriber");

    eprintln!("Waiting up to 60 s for a Tracy viewer to connect...");
    let deadline = Instant::now() + Duration::from_secs(60);
    while !Client::is_connected() {
        assert!(
            Instant::now() < deadline,
            "no Tracy viewer connected within 60 s"
        );
        thread::sleep(Duration::from_millis(100));
    }

    thread::scope(|s| {
        thread::Builder::new()
            .name("exitium-worker-0".into())
            .spawn_scoped(s, || {
                for _ in 0..FRAMES {
                    profile_scope!("exitium_profiler::smoke::job");
                    thread::sleep(Duration::from_millis(8));
                }
            })
            .expect("spawn the worker thread");

        for frame in 0..FRAMES {
            {
                profile_scope!("exitium_profiler::smoke::frame");
                {
                    profile_scope!("exitium_profiler::smoke::update");
                    let len = 10 + frame % 2;
                    let _fields = tracing::info_span!(
                        target: "exitium",
                        "exitium_profiler::smoke::fields",
                        len
                    )
                    .entered();
                    thread::sleep(Duration::from_millis(4));
                }
                {
                    profile_scope!("exitium_profiler::smoke::render");
                    thread::sleep(Duration::from_millis(8));
                }
            }
            mark_frame();
        }
    });

    // Give the client time to send the last frames before the process exits.
    thread::sleep(Duration::from_secs(1));
}
