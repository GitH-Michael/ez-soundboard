//! The PipeWire tools the tests run (`pw()`) have a time limit: a tool that stops answering
//! fails its test, named, instead of hanging it (`cargo test` has no limit per test).
//! Needs no PipeWire: `pw()` runs plain commands here (Unix ones: `echo`, `sleep`, `head`).

#![cfg(unix)]

mod common;

use std::panic;
use std::time::{Duration, Instant};

use common::pipewire::{pw, TOOL_LIMIT};

#[test]
fn a_tool_that_does_not_answer_fails_within_its_limit_and_is_named() {
    let start = Instant::now();
    let failed = panic::catch_unwind(|| pw("sleep", &["60"])).expect_err("a 60 s tool passed");
    let waited = start.elapsed();
    let message = failed
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| failed.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        .unwrap_or_default();
    assert!(
        message.contains("sleep 60"),
        "the failure names the tool and its arguments: {message:?}"
    );
    assert!(
        waited >= TOOL_LIMIT && waited < TOOL_LIMIT + Duration::from_secs(5),
        "failed after {:.1} s, the limit is {:.0} s",
        waited.as_secs_f32(),
        TOOL_LIMIT.as_secs_f32()
    );
}

#[test]
fn a_tool_that_answers_gives_its_output() {
    assert_eq!(pw("echo", &["hello"]), "hello\n");
}

#[test]
fn a_long_output_is_read_whole() {
    // More than a pipe holds (64 KiB), as a big `pw-dump` can be: the tool must not
    // block on a full pipe while the test waits for it to end.
    assert_eq!(pw("head", &["-c", "1000000", "/dev/zero"]).len(), 1_000_000);
}
