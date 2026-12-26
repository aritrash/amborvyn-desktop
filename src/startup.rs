/*
 * Filename: startup.rs
 * Purpose: Orchestrates subsystem diagnostics and produces the persistent boot summary.
 */

mod test_arch;
mod test_cpu;
mod test_memory;
mod test_mmu;
mod test_fs;
mod test_pcie;
mod test_exceptions;

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, GREEN, RED, WHITE, YELLOW};
use crate::memory::fdt::{FdtError, MemoryDiscovery};
use crate::arch::aarch64::cpu;
use crate::platform::bcm2711::pcie;

struct TestResults {
    passed: u32,
    failed: u32,
    errors: u32,
    layout_passed: bool,
    exception_vectors_passed: bool,
    buddy_allocator_passed: bool,
    mmu_preparation_passed: bool,
    mmu_activation_readiness_passed: bool,
    mmu_activation_passed: bool,
    mmu_hardware_translation_passed: bool,
    gpt_parser_passed: bool,
}

struct MemorySummary {
    total_ram: u64,
    regions: usize,
    reservations: usize,
}

impl TestResults {
    const fn new() -> Self {
        Self {
            passed: 0,
            failed: 0,
            errors: 0,
            layout_passed: false,
            exception_vectors_passed: false,
            buddy_allocator_passed: false,
            mmu_preparation_passed: false,
            mmu_activation_readiness_passed: false,
            mmu_activation_passed: false,
            mmu_hardware_translation_passed: false,
            gpt_parser_passed: false,
        }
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

fn print_cpu_summary(console: &mut Logger<'_, '_>) {
    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "CPU                Broadcom BCM2711 | 4-core Cortex-A72 | AArch64 ({} online)", cpu::online_count());
}

fn print_summary(console: &mut Logger<'_, '_>, results: &TestResults, memory: Option<&MemorySummary>, topology: Option<&pcie::PcieDmaTopology>) {
    console.set_colors(GREEN, BLACK);
    let _ = writeln!(console, "\n========================================");
    let _ = writeln!(console, "        AMBORVYN BOOT SUMMARY");
    let _ = writeln!(console, "========================================");
    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "Kernel             [ PASS ]");
    let _ = writeln!(console, "Generic Timer      [{}]", if results.failed == 0 && results.errors == 0 { " PASS " } else { "CHECK " });
    let _ = writeln!(console, "FDT Discovery      [{}]", if memory.is_some() { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Physical Memory    [{}]", if memory.is_some() { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Buddy Allocator    [{}]", if results.buddy_allocator_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Kernel Layout      [{}]", if results.layout_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "Exception Vectors  [{}]", if results.exception_vectors_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "MMU Preparation    [{}]", if results.mmu_preparation_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "MMU Readiness      [{}]", if results.mmu_activation_readiness_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "MMU Activation     [{}]", if results.mmu_activation_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "MMU Hardware Test  [{}]", if results.mmu_hardware_translation_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "GPT Partitioning   [{}]", if results.gpt_parser_passed { " PASS " } else { "FAILED" });
    let _ = writeln!(console, "----------------------------------------");
    let _ = writeln!(console, "Tests Passed       {}", results.passed);
    let _ = writeln!(console, "Tests Failed       {}", results.failed);
    let _ = writeln!(console, "Tests Errored      {}", results.errors);
    print_cpu_summary(console);

    if let Some(memory) = memory {
        let _ = writeln!(console, "RAM                {} MiB", memory.total_ram / (1024 * 1024));
        let _ = writeln!(console, "Memory Regions     {}", memory.regions);
        let _ = writeln!(console, "Reservations       {}", memory.reservations);
    } else {
        let _ = writeln!(console, "Memory             UNAVAILABLE");
    }

    if let Some(topology) = topology {
        if let Some(range) = topology.dma_ranges().first() {
            let _ = writeln!(console, "PCIe DMA           [PASS] PCI {:#018x} -> CPU {:#018x} | {} MiB", range.pci_base, range.cpu_base, range.size / (1024 * 1024));
        } else {
            let _ = writeln!(console, "PCIe DMA           [UNAVAILABLE]");
        }
    } else {
        let _ = writeln!(console, "PCIe DMA           [UNAVAILABLE]");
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

    test_arch::run(logger, &mut results);
    test_cpu::run(logger, &mut results);
    test_memory::test_kernel_layout(logger, &mut results);
    test_fs::run(logger, &mut results);

    let memory_result = test_memory::discover(logger, &mut results, memory_discovery);
    let (discovery, memory) = match memory_result {
        Some((discovery, summary)) => (Some(discovery), Some(summary)),
        None => (None, None),
    };

    let pcie_topology = test_pcie::run(logger, discovery.as_ref());

    test_exceptions::run(logger, &mut results);

    let buddy_passed = match discovery.as_ref() {
        Some(discovery) => test_memory::initialize_buddy_allocator(logger, &mut results, discovery),
        None => {
            logger.error("[ERROR] Buddy allocator skipped: memory discovery unavailable");
            false
        }
    };

    let mmu_passed = match (discovery.as_ref(), buddy_passed) {
        (Some(discovery), true) => test_mmu::run(logger, &mut results, discovery),
        _ => {
            logger.error("[ERROR] MMU activation skipped: prerequisites unavailable");
            false
        }
    };

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "--------------------------------");
    let _ = writeln!(logger, "[INFO] Passed: {}", results.passed);
    let _ = writeln!(logger, "[INFO] Failed: {}", results.failed);
    let _ = writeln!(logger, "[INFO] Errors: {}", results.errors);

    let successful = results.successful() && mmu_passed;
    print_summary(logger, &results, memory.as_ref(), pcie_topology.as_ref());
    successful
}