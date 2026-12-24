/*
 * Filename: startup.rs
 * Purpose: Runs hardware self-tests and produces a persistent boot summary.
 */

use core::fmt::Write;
use crate::arch::aarch64::timer;
use crate::graphics::text::Console;
use crate::graphics::text::console::{BLACK, GREEN, RED, WHITE, YELLOW};
use crate::memory::fdt::{FdtError, MemoryDiscovery};

const TEST_DELAY_MS: u64 = 100;
const DELAY_TOLERANCE_PERCENT: u128 = 5;

struct TestResults {
    passed: u32,
    failed: u32,
    errors: u32,
}

struct MemorySummary {
    total_ram: u64,
    regions: usize,
    reservations: usize,
}

impl TestResults {
    const fn new() -> Self {
        Self { passed: 0, failed: 0, errors: 0 }
    }

    fn pass(&mut self, console: &mut Console<'_>, name: &str) {
        self.passed += 1;
        console.set_colors(GREEN, BLACK);
        let _ = writeln!(console, "[PASS] {}", name);
    }

    fn fail(&mut self, console: &mut Console<'_>, name: &str) {
        self.failed += 1;
        console.set_colors(RED, BLACK);
        let _ = writeln!(console, "[FAILED] {}", name);
    }

    fn error(&mut self, console: &mut Console<'_>, name: &str) {
        self.errors += 1;
        console.set_colors(YELLOW, BLACK);
        let _ = writeln!(console, "[ERROR] {}", name);
    }

    fn successful(&self) -> bool {
        self.failed == 0 && self.errors == 0
    }
}

fn test_counter_frequency(console: &mut Console<'_>, results: &mut TestResults) -> u64 {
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

fn test_counter_monotonicity(console: &mut Console<'_>, results: &mut TestResults) {
    let first = timer::ticks();
    let second = timer::ticks();

    if second >= first {
        results.pass(console, "Generic counter monotonicity");
    } else {
        results.fail(console, "Generic counter monotonicity");
    }
}

fn test_delay_accuracy(console: &mut Console<'_>, results: &mut TestResults, frequency: u64) {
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

fn test_memory_discovery(console: &mut Console<'_>, results: &mut TestResults, discovery: Result<MemoryDiscovery, FdtError>) -> Option<MemorySummary> {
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

fn print_summary(console: &mut Console<'_>, results: &TestResults, memory: Option<&MemorySummary>) {
    console.set_colors(GREEN, BLACK);
    let _ = writeln!(console, "\n========================================");
    let _ = writeln!(console, "        AMBORVYN BOOT SUMMARY");
    let _ = writeln!(console, "========================================");

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "Kernel             [ PASS ]");
    let _ = writeln!(console, "Generic Timer      [{}]", if results.failed == 0 && results.errors == 0 { " PASS " } else { "CHECK " });
    let _ = writeln!(console, "FDT Discovery      [{}]", if memory.is_some() { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Physical Memory    [{}]", if memory.is_some() { " PASS " } else { "FAILED" });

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

pub fn run(console: &mut Console<'_>, memory_discovery: Result<MemoryDiscovery, FdtError>) -> bool {
    let mut results = TestResults::new();

    console.set_colors(GREEN, BLACK);
    let _ = writeln!(console, "\nAMBORVYN STARTUP DIAGNOSTICS");
    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "--------------------------------");

    let frequency = test_counter_frequency(console, &mut results);
    test_counter_monotonicity(console, &mut results);
    test_delay_accuracy(console, &mut results, frequency);

    let memory = test_memory_discovery(console, &mut results, memory_discovery);

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "--------------------------------");
    let _ = writeln!(console, "[INFO] Passed: {}", results.passed);
    let _ = writeln!(console, "[INFO] Failed: {}", results.failed);
    let _ = writeln!(console, "[INFO] Errors: {}", results.errors);

    let successful = results.successful();

    print_summary(console, &results, memory.as_ref());

    successful
}