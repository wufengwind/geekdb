//! Independent resource acceptance for R01 / R02 / R03 / R15.
//!
//! Thresholds come from `spec/PRODUCT_REQUIREMENTS_V1.md`,
//! `spec/v1/acceptance-map.md` and `spec/v1/independent-acceptance.md`.
//! Only the public `geekdb::v1` API is used; R01 runs its database work in a
//! real child process and measures `/proc/<pid>/status:VmHWM`.
//!
//! Run:
//!   cargo test --release --test v1_resource_acceptance -- --test-threads=1 --nocapture
//!
//! The heavy tests serialize on one lock, so `--test-threads=1` is recommended
//! even though it is not strictly required for correctness.

mod common;

use common::{
    perf_child_body, perf_parent, r01_child_body, r01_parent, r02_run, r03_run,
};

#[test]
fn r01_bounded_memory_256mib_peak_rss_under_128mib() {
    r01_parent("r01_resource_child");
}

#[test]
fn r01_resource_child() {
    r01_child_body();
}

#[test]
fn r02_primary_key_pages_below_five_percent_of_full_scan() {
    r02_run();
}

#[test]
fn r03_one_row_update_wal_under_1mib_on_100mib_baseline() {
    r03_run();
}

#[test]
fn r15_release_100k_three_round_workload_and_hard_thresholds() {
    perf_parent("r15_perf_child");
}

#[test]
fn r15_perf_child() {
    perf_child_body();
}