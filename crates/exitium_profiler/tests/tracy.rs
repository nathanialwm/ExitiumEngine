//! `init_tracy` and `mark_frame` in a `tracy` build, with no Tracy viewer.
//!
//! The global subscriber is set once per process, so this file holds a single
//! test: each test file is its own process.

#![cfg(all(feature = "tracy", not(target_arch = "wasm32")))]

use std::error::Error;

use exitium_profiler::{init_tracy, mark_frame, profile_scope};

#[test]
fn init_tracy_installs_the_subscriber_once() {
    assert!(!tracing::dispatcher::has_been_set());
    init_tracy().expect("the first call installs the subscriber");
    assert!(tracing::dispatcher::has_been_set());

    let err = init_tracy().expect_err("the second call finds a subscriber already set");
    assert!(
        err.to_string()
            .contains("already has a global tracing subscriber"),
        "unexpected message: {err}"
    );
    assert!(err.source().is_some());

    // Spans on two threads and frame marks run through the Tracy layer
    // without a connected viewer.
    for _ in 0..3 {
        {
            profile_scope!("exitium_profiler::tests::frame");
            profile_scope!("exitium_profiler::tests::update");
        }
        mark_frame();
    }
    std::thread::spawn(|| {
        profile_scope!("exitium_profiler::tests::other_thread");
    })
    .join()
    .unwrap();
}
