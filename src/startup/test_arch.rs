/*
 * Filename: test_arch.rs
 * Purpose: Runs AArch64 architectural timer and cache diagnostics.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, WHITE};
use crate::arch::aarch64::{cache, timer};
use super::TestResults;

const TEST_DELAY_MS: u64 = 100;
const DELAY_TOLERANCE_PERCENT: u128 = 5;

fn test_counter_frequency(console: &mut Logger<'_, '_>, results: &mut TestResults) -> u64 {
    let frequency = timer::frequency();

    if frequency == 0 {
        results.error(console, "Generic timer frequency unavailable");
        return 0;
    }

    results.pass(console, "Generic timer frequency available");
    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "[INFO] Counter frequency: {} Hz", frequency);
    frequency
}

fn test_counter_monotonicity(console: &mut Logger<'_, '_>, results: &mut TestResults) {
    let first = timer::ticks();
    let second = timer::ticks();

    if second >= first {
        results.pass(console, "Generic counter monotonicity");
    } else {
        results.fail(console, "Generic counter monotonicity");
    }
}

fn test_delay_accuracy(console: &mut Logger<'_, '_>, results: &mut TestResults, frequency: u64) {
    if frequency == 0 {
        results.error(console, "Timer delay accuracy (frequency unavailable)");
        return;
    }

    let start = timer::ticks();
    timer::delay_ms(TEST_DELAY_MS);
    let elapsed = timer::ticks().wrapping_sub(start);
    let expected = frequency as u128 * TEST_DELAY_MS as u128 / 1000;
    let actual = elapsed as u128;
    let difference = actual.abs_diff(expected);
    let tolerance = expected * DELAY_TOLERANCE_PERCENT / 100 + 2;

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "[INFO] Expected ticks: {}", expected);
    let _ = writeln!(console, "[INFO] Actual ticks: {}", elapsed);

    if actual >= expected && difference <= tolerance {
        results.pass(console, "Generic timer delay accuracy");
    } else {
        results.fail(console, "Generic timer delay accuracy");
    }
}

fn test_cache_primitives(console: &mut Logger<'_, '_>, results: &mut TestResults) {
    let line_size = cache::data_cache_line_size();
    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "[INFO] Data cache line size: {} bytes", line_size);

    if line_size >= 4 && line_size.is_power_of_two() {
        results.pass(console, "AArch64 data-cache line-size discovery");
    } else {
        results.fail(console, "AArch64 data-cache line-size discovery");
    }

    let probe = 0u8;
    let zero_length_passed = unsafe { cache::clean_to_poc(&probe, 0).is_ok() };

    if zero_length_passed {
        results.pass(console, "AArch64 zero-length cache range handling");
    } else {
        results.fail(console, "AArch64 zero-length cache range handling");
    }
}

pub(super) fn run(logger: &mut Logger<'_, '_>, results: &mut TestResults) {
    test_cache_primitives(logger, results);
    let frequency = test_counter_frequency(logger, results);
    test_counter_monotonicity(logger, results);
    test_delay_accuracy(logger, results, frequency);
}