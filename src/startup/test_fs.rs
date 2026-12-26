/*
 * Filename: test_fs.rs
 * Purpose: Runs block-device geometry and GPT parser diagnostics.
 */

use crate::console::Logger;
use super::TestResults;

pub(super) fn run(logger: &mut Logger<'_, '_>, results: &mut TestResults) {
    if crate::drivers::storage::tests::run() {
        results.pass(logger, "Block-device geometry and sector validation");
    } else {
        results.fail(logger, "Block-device geometry and sector validation");
    }

    let diagnostic = crate::drivers::storage::gpt::self_test_diagnostic();
    results.gpt_parser_passed = diagnostic == "GPT PASS: primary and backup recovery";

    if results.gpt_parser_passed {
        results.pass(logger, "GPT header, partition and backup recovery");
    } else {
        results.fail(logger, diagnostic);
    }
}