//! R15 release performance and resource baseline.
//!
//! The ignored tests are the explicitly-run baseline. The frozen command is:
//!   cargo test --release --test v1_perf -- --ignored --nocapture
//!
//! `r15_reassert_r01` / `r15_reassert_r02` / `r15_reassert_r03` re-run the three
//! hard thresholds in the same release profile instead of citing old results.
//! All heavy work serializes on one lock so the measurements are not distorted.

mod common;

use common::{
    perf_child_body, perf_parent, r01_child_body, r01_parent, r02_run, r03_run,
};

#[test]
fn perf_child() {
    perf_child_body();
}

#[test]
#[ignore]
fn r15_performance_baseline() {
    perf_parent("perf_child");
}

#[test]
fn r15_r01_child() {
    r01_child_body();
}

#[test]
#[ignore]
fn r15_reassert_r01() {
    r01_parent("r15_r01_child");
}

#[test]
#[ignore]
fn r15_reassert_r02() {
    r02_run();
}

#[test]
#[ignore]
fn r15_reassert_r03() {
    r03_run();
}