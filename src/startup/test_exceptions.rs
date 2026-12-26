/*
 * Filename: test_exceptions.rs
 * Purpose: Tests AArch64 exception-vector installation.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, WHITE};
use crate::arch::aarch64::exception;
use super::TestResults;

pub(super) fn run(logger: &mut Logger<'_, '_>, results: &mut TestResults) {
    if exception::initialize() {
        results.pass(logger, "AArch64 exception vector installation");
        logger.set_colors(WHITE, BLACK);
        results.exception_vectors_passed = true;
        let _ = writeln!(logger, "[INFO] VBAR_EL1: installed and verified");
    } else {
        results.fail(logger, "AArch64 exception vector installation");
    }
}