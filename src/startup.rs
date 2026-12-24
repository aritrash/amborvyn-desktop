/*
 * Filename: startup.rs
 * Purpose: Runs hardware self-tests, validates the kernel memory layout and produces a persistent boot summary.
 */

use core::fmt::Write;
use crate::arch::aarch64::timer;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, GREEN, RED, WHITE, YELLOW};
use crate::memory::fdt::{FdtError, MemoryDiscovery};
use crate::memory::layout;

const TEST_DELAY_MS: u64 = 100;
const DELAY_TOLERANCE_PERCENT: u128 = 5;

struct TestResults {
    passed: u32,
    failed: u32,
    errors: u32,
    layout_passed: bool,
}

struct MemorySummary {
    total_ram: u64,
    regions: usize,
    reservations: usize,
}

impl TestResults {
    const fn new() -> Self {
        Self { passed: 0, failed: 0, errors: 0, layout_passed: false }
    }

    fn pass(&mut self, console: &mut Logger<'_, '_>, name: &str) {
        self.passed += 1;
        console.set_colors(GREEN, BLACK);
        let _ = writeln!(console, "[PASS] {}", name);
    }

    fn fail(&mut self, console: &mut Logger<'_, '_>, name: &str) {
        self.failed += 1;
        console.set_colors(RED, BLACK);
        let _ = writeln!(console, "[FAILED] {}", name);
    }

    fn error(&mut self, console: &mut Logger<'_, '_>, name: &str) {
        self.errors += 1;
        console.set_colors(YELLOW, BLACK);
        let _ = writeln!(console, "[ERROR] {}", name);
    }

    fn successful(&self) -> bool {
        self.failed == 0 && self.errors == 0
    }
}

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

fn test_kernel_layout(console: &mut Logger<'_, '_>, results: &mut TestResults) {
    let kernel = layout::current();

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "[INFO] Kernel image: {:#010x} - {:#010x}", kernel.start, kernel.end);
    let _ = writeln!(console, "[INFO] Text: {:#010x} - {:#010x}", kernel.text_start, kernel.text_end);
    let _ = writeln!(console, "[INFO] RO data: {:#010x} - {:#010x}", kernel.rodata_start, kernel.rodata_end);
    let _ = writeln!(console, "[INFO] Data: {:#010x} - {:#010x}", kernel.data_start, kernel.data_end);
    let _ = writeln!(console, "[INFO] BSS: {:#010x} - {:#010x}", kernel.bss_start, kernel.bss_end);
    let _ = writeln!(console, "[INFO] Kernel stack: {:#010x} - {:#010x}", kernel.stack_bottom, kernel.stack_top);
    let _ = writeln!(console, "[INFO] Exception stacks: {:#010x} - {:#010x}", kernel.exception_stacks_start, kernel.exception_stacks_end);

    if layout::validate(&kernel) {
        results.layout_passed = true;
        results.pass(console, "Kernel linker layout and stack boundaries");
    } else {
        results.fail(console, "Kernel linker layout and stack boundaries");
    }
}

fn test_memory_discovery(console: &mut Logger<'_, '_>, results: &mut TestResults, discovery: Result<MemoryDiscovery, FdtError>) -> Option<MemorySummary> {
    let discovery = match discovery {
        Ok(discovery) => discovery,
        Err(error) => {
            console.set_colors(WHITE, BLACK);
            let _ = writeln!(console, "[INFO] FDT discovery error: {:?}", error);
            results.error(console, "FDT memory discovery");
            return None;
        }
    };

    results.pass(console, "FDT header and structure validation");
    results.pass(console, "Physical RAM discovery");
    results.pass(console, "Memory reservation discovery");

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "[INFO] FDT size: {} bytes", discovery.fdt_size);
    let _ = writeln!(console, "[INFO] RAM regions: {}", discovery.memory.len());
    let _ = writeln!(console, "[INFO] Total RAM: {} MiB", discovery.total_ram / (1024 * 1024));
    let _ = writeln!(console, "[INFO] Reservations: {}", discovery.reservations.len());

    for (index, region) in discovery.memory.iter().enumerate() {
        let _ = writeln!(console, "[RAM {}] Base: {:#010x}", index, region.base);
        let _ = writeln!(console, "[RAM {}] Size: {} MiB", index, region.size / (1024 * 1024));
    }

    for (index, reservation) in discovery.reservations.iter().enumerate() {
        let _ = writeln!(console, "[RES {}] {:?}: {:#010x} + {:#x}", index, reservation.reason, reservation.base, reservation.size);
    }

    Some(MemorySummary {
        total_ram: discovery.total_ram,
        regions: discovery.memory.len(),
        reservations: discovery.reservations.len(),
    })
}

fn print_summary(console: &mut Logger<'_, '_>, results: &TestResults, memory: Option<&MemorySummary>) {
    console.set_colors(GREEN, BLACK);
    let _ = writeln!(console, "\n========================================");
    let _ = writeln!(console, "        AMBORVYN BOOT SUMMARY");
    let _ = writeln!(console, "========================================");

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "Kernel             [ PASS ]");
    let _ = writeln!(console, "Generic Timer      [{}]", if results.failed == 0 && results.errors == 0 { " PASS " } else { "CHECK " });
    let _ = writeln!(console, "FDT Discovery      [{}]", if memory.is_some() { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Physical Memory    [{}]", if memory.is_some() { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Kernel Layout      [{}]", if results.layout_passed { " PASS " } else { "FAILED" });

    let _ = writeln!(console, "----------------------------------------");
    let _ = writeln!(console, "Tests Passed       {}", results.passed);
    let _ = writeln!(console, "Tests Failed       {}", results.failed);
    let _ = writeln!(console, "Tests Errored      {}", results.errors);

    if let Some(memory) = memory {
        let _ = writeln!(console, "RAM                {} MiB", memory.total_ram / (1024 * 1024));
        let _ = writeln!(console, "Memory Regions     {}", memory.regions);
        let _ = writeln!(console, "Reservations       {}", memory.reservations);
    } else {
        let _ = writeln!(console, "Memory             UNAVAILABLE");
    }

    let _ = writeln!(console, "----------------------------------------");

    if results.successful() {
        console.set_colors(GREEN, BLACK);
        let _ = writeln!(console, "BOOT STATUS: SUCCESS");
    } else {
        console.set_colors(RED, BLACK);
        let _ = writeln!(console, "BOOT STATUS: FAILED");
    }

    console.set_colors(GREEN, BLACK);
    let _ = writeln!(console, "========================================");
}

pub fn run(logger: &mut Logger<'_, '_>, memory_discovery: Result<MemoryDiscovery, FdtError>) -> bool {
    let mut results = TestResults::new();

    logger.set_colors(GREEN, BLACK);
    let _ = writeln!(logger, "\nAMBORVYN STARTUP DIAGNOSTICS");
    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "--------------------------------");

    let frequency = test_counter_frequency(logger, &mut results);
    test_counter_monotonicity(logger, &mut results);
    test_delay_accuracy(logger, &mut results, frequency);
    test_kernel_layout(logger, &mut results);

    let memory = test_memory_discovery(logger, &mut results, memory_discovery);

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "--------------------------------");
    let _ = writeln!(logger, "[INFO] Passed: {}", results.passed);
    let _ = writeln!(logger, "[INFO] Failed: {}", results.failed);
    let _ = writeln!(logger, "[INFO] Errors: {}", results.errors);

    let successful = results.successful();
    print_summary(logger, &results, memory.as_ref());

    successful
}