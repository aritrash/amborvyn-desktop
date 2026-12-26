/*
 * Filename: startup.rs
 * Purpose: Orchestrates subsystem diagnostics and produces the persistent
 *          boot summary, including detailed PCIe controller diagnostics.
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
    pcie_subsystem_passed: bool,
    pcie_stage: &'static str,
    pcie_diagnostic: &'static str,
    pcie_raw_id: u32,
    pcie_raw_id_valid: bool,
    pcie_host_status: u32,
    pcie_host_status_valid: bool,
    pcie_revision: u32,
    pcie_revision_valid: bool,
    pcie_misc_control: u32,
    pcie_misc_control_valid: bool,
    pcie_hard_debug: u32,
    pcie_hard_debug_valid: bool,
    pcie_reset_control: u32,
    pcie_reset_control_valid: bool,
    pcie_root_raw_id: u32,
    pcie_root_raw_id_valid: bool,
    pcie_register_base: u64,
    pcie_register_base_valid: bool,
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
            pcie_subsystem_passed: false,
            pcie_stage: "Not started",
            pcie_diagnostic: "No diagnostic available",
            pcie_raw_id: 0,
            pcie_raw_id_valid: false,
            pcie_host_status: 0,
            pcie_host_status_valid: false,
            pcie_revision: 0,
            pcie_revision_valid: false,
            pcie_misc_control: 0,
            pcie_misc_control_valid: false,
            pcie_hard_debug: 0,
            pcie_hard_debug_valid: false,
            pcie_reset_control: 0,
            pcie_reset_control_valid: false,
            pcie_root_raw_id: 0,
            pcie_root_raw_id_valid: false,
            pcie_register_base: 0,
            pcie_register_base_valid: false,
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
    let _ = writeln!(
        console,
        "CPU                Broadcom BCM2711 | 4-core Cortex-A72 | AArch64 ({} online)",
        cpu::online_count()
    );
}

fn print_summary(
    console: &mut Logger<'_, '_>,
    results: &TestResults,
    memory: Option<&MemorySummary>,
    topology: Option<&pcie::PcieDmaTopology>,
    mmu_passed: bool,
    pcie_passed: bool,
) {
    console.set_colors(GREEN, BLACK);
    let _ = writeln!(console, "\n========================================");
    let _ = writeln!(console, "        AMBORVYN BOOT SUMMARY");
    let _ = writeln!(console, "========================================");

    console.set_colors(WHITE, BLACK);

    let _ = writeln!(console, "Kernel             [ PASS ]");
    let _ = writeln!(
        console,
        "Generic Timer      [{}]",
        if results.failed == 0 && results.errors == 0 { " PASS " } else { "CHECK " }
    );
    let _ = writeln!(
        console,
        "FDT Discovery      [{}]",
        if memory.is_some() { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "Physical Memory    [{}]",
        if memory.is_some() { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "Buddy Allocator    [{}]",
        if results.buddy_allocator_passed { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "Kernel Layout      [{}]",
        if results.layout_passed { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "Exception Vectors  [{}]",
        if results.exception_vectors_passed { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "MMU Subsystem      [{}]",
        if mmu_passed { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "PCIe Subsystem     [{}]",
        if pcie_passed { " PASS " } else { "FAILED" }
    );
    let _ = writeln!(
        console,
        "GPT Partitioning   [{}]",
        if results.gpt_parser_passed { " PASS " } else { "FAILED" }
    );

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
            let _ = writeln!(
                console,
                "PCIe DMA           [PASS] PCI {:#018x} -> CPU {:#018x} | {} MiB",
                range.pci_base,
                range.cpu_base,
                range.size / (1024 * 1024)
            );
        } else {
            let _ = writeln!(console, "PCIe DMA           [UNAVAILABLE]");
        }

        let _ = writeln!(console, "PCIe DMA Ranges    {}", topology.dma_range_count());

        let _ = writeln!(console, "PCIe Outbound Map  {}", topology.outbound_range_count());

        for (index, range) in topology.outbound_ranges().iter().enumerate() {
            let _ = writeln!(
                console,
                "  OUTBOUND {}       PCI {:#018x} -> CPU {:#018x} | {} MiB",
                index,
                range.pci_base,
                range.cpu_base,
                range.size / (1024 * 1024)
            );
        }

        let _ = writeln!(
            console,
            "PCIe SCB Total     {} MiB",
            topology.total_scb_size().map(|size| size / (1024 * 1024)).unwrap_or(0)
        );

        let _ = writeln!(
            console,
            "PCIe SCB Regions   {}{}",
            topology.scb_size_count(),
            if topology.scb_sizes_inferred() { " (INFERRED)" } else { "" }
        );

        for (index, size) in topology.scb_sizes().iter().enumerate() {
            let _ = writeln!(
                console,
                "  SCB {}             {} MiB",
                index,
                size / (1024 * 1024)
            );
        }
    } else {
        let _ = writeln!(console, "PCIe DMA           [UNAVAILABLE]");
        let _ = writeln!(console, "PCIe Outbound Map  [UNAVAILABLE]");
        let _ = writeln!(console, "PCIe SCB           [UNAVAILABLE]");
    }

    let _ = writeln!(console, "----------------------------------------");
    let _ = writeln!(console, "PCIe Controller Diagnostics");

    if results.pcie_register_base_valid {
        let _ = writeln!(console, "PCIe Register Base : {:#018x}", results.pcie_register_base);
    } else {
        let _ = writeln!(console, "PCIe Register Base : NOT READ");
    }

    if results.pcie_host_status_valid {
        let _ = writeln!(console, "PCIe Host Status   : {:#010x}", results.pcie_host_status);
    } else {
        let _ = writeln!(console, "PCIe Host Status   : NOT READ");
    }

    if results.pcie_revision_valid {
        let _ = writeln!(console, "PCIe Revision      : {:#010x}", results.pcie_revision);
    } else {
        let _ = writeln!(console, "PCIe Revision      : NOT READ");
    }

    if results.pcie_misc_control_valid {
        let _ = writeln!(console, "PCIe Misc Control  : {:#010x}", results.pcie_misc_control);
    } else {
        let _ = writeln!(console, "PCIe Misc Control  : NOT READ");
    }

    if results.pcie_hard_debug_valid {
        let _ = writeln!(console, "PCIe Hard Debug    : {:#010x}", results.pcie_hard_debug);
    } else {
        let _ = writeln!(console, "PCIe Hard Debug    : NOT READ");
    }

    if results.pcie_reset_control_valid {
        let _ = writeln!(console, "PCIe Reset Control : {:#010x}", results.pcie_reset_control);
    } else {
        let _ = writeln!(console, "PCIe Reset Control : NOT READ");
    }

    if results.pcie_root_raw_id_valid {
        let _ = writeln!(console, "PCIe Root ID       : {:#010x}", results.pcie_root_raw_id);
    } else {
        let _ = writeln!(console, "PCIe Root ID       : NOT READ");
    }

    if results.pcie_raw_id_valid {
        let _ = writeln!(console, "VL805 Raw ID       : {:#010x}", results.pcie_raw_id);
    } else {
        let _ = writeln!(console, "VL805 Raw ID       : NOT READ");
    }

    let _ = writeln!(console, "PCIe Stage         : {}", results.pcie_stage);
    let _ = writeln!(console, "PCIe Diagnostic    : {}", results.pcie_diagnostic);

    let _ = writeln!(console, "----------------------------------------");

    if results.successful() && mmu_passed && pcie_passed {
        console.set_colors(GREEN, BLACK);
        let _ = writeln!(console, "BOOT STATUS: SUCCESS");
    } else {
        console.set_colors(RED, BLACK);
        let _ = writeln!(console, "BOOT STATUS: FAILED");
    }

    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "========================================");
}

pub fn run(
    logger: &mut Logger<'_, '_>,
    memory_discovery: Result<MemoryDiscovery, FdtError>,
) -> bool {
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

    let pcie_topology = match discovery.as_ref() {
        Some(discovery) => match pcie::discover(
            discovery.fdt_address as usize,
            discovery.fdt_size,
        ) {
            Ok(topology) => Some(topology),
            Err(error) => {
                logger.set_colors(WHITE, BLACK);
                let _ = writeln!(logger, "[INFO] PCIe discovery unavailable: {:?}", error);
                None
            }
        },
        None => None,
    };

    test_exceptions::run(logger, &mut results);

    let buddy_passed = match discovery.as_ref() {
        Some(discovery) => {
            test_memory::initialize_buddy_allocator(logger, &mut results, discovery)
        }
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

    let pcie_passed = if mmu_passed {
        let passed = test_pcie::run(logger, &mut results, pcie_topology.as_ref());
        results.pcie_subsystem_passed = passed;
        passed
    } else {
        results.pcie_stage = "MMU prerequisite";
        results.pcie_diagnostic = "PCIe tests skipped because MMU activation failed";
        results.error(logger, "PCIe subsystem tests skipped: MMU activation unavailable");
        false
    };

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "--------------------------------");
    let _ = writeln!(logger, "[INFO] Passed: {}", results.passed);
    let _ = writeln!(logger, "[INFO] Failed: {}", results.failed);
    let _ = writeln!(logger, "[INFO] Errors: {}", results.errors);

    let successful = results.successful() && mmu_passed && pcie_passed;

    print_summary(
        logger,
        &results,
        memory.as_ref(),
        pcie_topology.as_ref(),
        mmu_passed,
        pcie_passed,
    );

    successful
}