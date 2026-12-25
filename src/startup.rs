/*
 * Filename: startup.rs
 * Purpose: Runs hardware self-tests, validates the kernel memory layout and produces a persistent boot summary.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, GREEN, RED, WHITE, YELLOW};
use crate::memory::fdt::{FdtError, MemoryDiscovery};
use crate::memory::layout;
use crate::arch::aarch64::{cache, cpu, percpu, exception, timer};
use crate::platform::bcm2711::pcie;

const TEST_DELAY_MS: u64 = 100;
const DELAY_TOLERANCE_PERCENT: u128 = 5;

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
    let zero_length_passed = unsafe {
        cache::clean_to_poc(&probe, 0).is_ok()
    };

    if zero_length_passed {
        results.pass(console, "AArch64 zero-length cache range handling");
    } else {
        results.fail(console, "AArch64 zero-length cache range handling");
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

fn test_memory_discovery(console: &mut Logger<'_, '_>, results: &mut TestResults, discovery: Result<MemoryDiscovery, FdtError>) -> Option<(MemoryDiscovery, MemorySummary)> {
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

    let summary = MemorySummary {
        total_ram: discovery.total_ram,
        regions: discovery.memory.len(),
        reservations: discovery.reservations.len(),
    };

    Some((discovery, summary))
}

fn test_cpu_topology(console: &mut Logger<'_, '_>, results: &mut TestResults) {
    console.set_colors(YELLOW, BLACK);
    let _ = writeln!(console, "[CPU] Entering topology test");

    cpu::reset_topology();
    let _ = writeln!(console, "[CPU] Topology reset");

    let mpidr = cpu::read_mpidr();
    let _ = writeln!(console, "[CPU] MPIDR read: {:#018x}", mpidr);

    let hardware_id = cpu::affinity_id(mpidr);
    let _ = writeln!(console, "[CPU] Hardware ID: {:#018x}", hardware_id);

    if !cpu::register_cpu(mpidr, true) {
        results.fail(console, "CPU topology registration");
        return;
    }
    let _ = writeln!(console, "[CPU] CPU registered");

    let logical_id = match cpu::finalize_topology(mpidr) {
        Some(id) => id,
        None => {
            results.fail(console, "CPU topology initialization");
            return;
        }
    };
    let _ = writeln!(console, "[CPU] Topology finalized");

    let current_id = cpu::current_cpu_id();
    let _ = writeln!(console, "[CPU] Current CPU lookup complete");

    if current_id == Some(logical_id) && cpu::cpu_count() == 1 && cpu::online_count() == 1 {
        results.pass(console, "AArch64 CPU topology initialization");
        console.set_colors(WHITE, BLACK);
        let _ = writeln!(console, "[INFO] Logical CPU: {}", logical_id);
        let _ = writeln!(console, "[INFO] Present CPUs: {}", cpu::cpu_count());
        let _ = writeln!(console, "[INFO] Online CPUs: {}", cpu::online_count());
    } else {
        results.fail(console, "AArch64 CPU topology initialization");
    }
}

fn test_percpu_initialization(console: &mut Logger<'_, '_>, results: &mut TestResults) {
    let logical_id = match cpu::current_cpu_id() {
        Some(id) => id,
        None => {
            results.fail(console, "Per-CPU initialization: CPU identification");
            return;
        }
    };

    let hardware_id = cpu::affinity_id(cpu::read_mpidr());

    if !percpu::initialize(logical_id, hardware_id) {
        results.fail(console, "Per-CPU initialization");
        return;
    }

    let current_logical_id = percpu::current_logical_id();
    let current_hardware_id = percpu::current_hardware_id();

    if current_logical_id == Some(logical_id) && current_hardware_id == Some(hardware_id) {
        results.pass(console, "Per-CPU initialization and TPIDR_EL1");
        console.set_colors(WHITE, BLACK);
        let _ = writeln!(console, "[INFO] Per-CPU logical ID: {}", logical_id);
        let _ = writeln!(console, "[INFO] Per-CPU hardware ID: {:#018x}", hardware_id);
    } else {
        results.fail(console, "Per-CPU initialization and TPIDR_EL1");
    }
}

fn print_cpu_summary(console: &mut Logger<'_, '_>) {
    console.set_colors(WHITE, BLACK);
    let _ = writeln!(console, "CPU                Broadcom BCM2711 | 4-core Cortex-A72 | AArch64 ({} online)", cpu::online_count());
}

fn test_exception_vectors(console: &mut Logger<'_, '_>, results: &mut TestResults) {
    if exception::initialize() {
        results.pass(console, "AArch64 exception vector installation");
        console.set_colors(WHITE, BLACK);
        results.exception_vectors_passed = true;
        let _ = writeln!(console, "[INFO] VBAR_EL1: installed and verified");
    } else {
        results.fail(console, "AArch64 exception vector installation");
    }
}

fn initialize_buddy_allocator(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
    match unsafe { crate::memory::buddy::initialize(discovery) } {
        Ok(()) => {
            let free_pages = unsafe { crate::memory::buddy::free_pages() };
            let free_memory = free_pages * crate::memory::buddy::PAGE_SIZE;

            let integrity_passed = unsafe { crate::memory::buddy::validate() };
            let self_test_passed = integrity_passed && unsafe { crate::memory::buddy::run_self_test() };

            if !self_test_passed {
                results.fail(logger, "Buddy allocator integrity and self-test");
                return false;
            }

            results.buddy_allocator_passed = true;
            results.pass(logger, "Buddy allocator initialization and self-test");
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] Free pages: {}", free_pages);
            let _ = writeln!(logger, "[INFO] Free memory: {} MiB", free_memory / (1024 * 1024));
            true
        }
        Err(error) => {
            let _ = writeln!(logger, "[ERROR] Buddy allocator initialization: {:?}", error);
            results.error(logger, "Buddy allocator initialization");
            false
        }
    }
}

fn prepare_mmu(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "\n[MMU] Beginning translation-table preparation");

    if crate::memory::mmu::prepare(discovery) {
        results.mmu_preparation_passed = true;
        results.pass(logger, "MMU translation-table preparation and register configuration");
        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "[INFO] Translation tables validated");
        let _ = writeln!(logger, "[INFO] MAIR_EL1, TCR_EL1 and TTBR0_EL1 configured");
        let _ = writeln!(logger, "[INFO] SCTLR_EL1.M remains disabled");
        true
    } else {
        results.fail(logger, "MMU translation-table preparation and register configuration");
        false
    }
}

fn test_mmu_activation_readiness(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "\n[MMU] Checking activation readiness");

    if crate::memory::mmu::activation_ready(discovery) {
        results.mmu_activation_readiness_passed = true;
        results.pass(logger, "MMU activation readiness");
        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "[INFO] Translation tables remain valid");
        let _ = writeln!(logger, "[INFO] MAIR_EL1 configuration verified");
        let _ = writeln!(logger, "[INFO] TCR_EL1 configuration verified");
        let _ = writeln!(logger, "[INFO] TTBR0_EL1 root table verified");
        let _ = writeln!(logger, "[INFO] SCTLR_EL1.M = 0 (translation disabled)");
        return true;
    }

    results.fail(logger, "MMU activation readiness");
    false
}

fn activate_mmu(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "\n[MMU] Beginning stage-1 translation activation");

    if !crate::memory::mmu::activation_ready(discovery) {
        results.fail(logger, "MMU pre-activation register and mapping verification");
        return false;
    }

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] MAIR_EL1 verified");
    let _ = writeln!(logger, "[INFO] TCR_EL1 verified");
    let _ = writeln!(logger, "[INFO] TTBR0_EL1 verified");
    let _ = writeln!(logger, "[INFO] Translation tables validated");
    let _ = writeln!(logger, "[INFO] SCTLR_EL1.M = 0");

    if !crate::memory::mmu::activate() {
        results.fail(logger, "MMU stage-1 translation activation");
        return false;
    }

    results.mmu_activation_passed = true;
    results.pass(logger, "MMU stage-1 translation activation");

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] SCTLR_EL1.M = 1");
    let _ = writeln!(logger, "[INFO] AArch64 stage-1 address translation enabled");

    true
}

fn test_mmu_hardware_address(logger: &mut Logger<'_, '_>, results: &mut TestResults, name: &str, virtual_address: u64) -> bool {
    match crate::memory::mmu::hardware_translate(virtual_address) {
        Some(physical_address) if physical_address == virtual_address => {
            results.pass(logger, name);
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] VA: {:#018x} -> PA: {:#018x}", virtual_address, physical_address);
            true
        }
        Some(physical_address) => {
            results.fail(logger, name);
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] VA: {:#018x} -> unexpected PA: {:#018x}", virtual_address, physical_address);
            false
        }
        None => {
            results.fail(logger, name);
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] Hardware translation fault at VA: {:#018x}", virtual_address);
            false
        }
    }
}

fn test_mmu_hardware_translation(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "\n[MMU] Testing hardware-backed stage-1 translations");

    let kernel = layout::current();
    let mut all_passed = true;

    // Kernel text.
    if kernel.text_start < kernel.text_end {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: kernel text", kernel.text_start);
    } else {
        results.fail(logger, "MMU hardware translation: kernel text section unavailable");
        all_passed = false;
    }

    // Kernel writable memory: prefer BSS, otherwise use initialized data.
    let writable_address = if kernel.bss_start < kernel.bss_end {
        Some(kernel.bss_start + (kernel.bss_end - kernel.bss_start) / 2)
    } else if kernel.data_start < kernel.data_end {
        Some(kernel.data_start + (kernel.data_end - kernel.data_start) / 2)
    } else {
        None
    };

    if let Some(address) = writable_address {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: kernel writable memory", address);
    } else {
        results.fail(logger, "MMU hardware translation: kernel writable section unavailable");
        all_passed = false;
    }

    // Active CPU stack.
    let stack_pointer: u64;
    unsafe {
        core::arch::asm!("mov {}, sp", out(reg) stack_pointer, options(nomem, nostack, preserves_flags));
    }

    if stack_pointer >= kernel.stack_bottom && stack_pointer < kernel.stack_top {
        let stack_page = stack_pointer & !0xFFF;
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: active stack", stack_page);
    } else {
        results.fail(logger, "MMU hardware translation: active stack outside linker boundaries");
        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "[INFO] SP: {:#018x}", stack_pointer);
        all_passed = false;
    }

    // Firmware framebuffer reservation.
    if let Some(reservation) = discovery.reservations.iter().find(|reservation| matches!(&reservation.reason, crate::memory::reservations::ReservationReason::Framebuffer)) {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: framebuffer", reservation.base);
    } else {
        results.fail(logger, "MMU hardware translation: framebuffer reservation unavailable");
        all_passed = false;
    }

    // Flattened device tree reservation.
    if let Some(reservation) = discovery.reservations.iter().find(|reservation| matches!(&reservation.reason, crate::memory::reservations::ReservationReason::DeviceTree)) {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: FDT", reservation.base);
    } else {
        results.fail(logger, "MMU hardware translation: FDT reservation unavailable");
        all_passed = false;
    }

    // BCM2711 peripheral aperture.
    all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: peripheral aperture", crate::platform::PERIPHERAL_BASE);

    results.mmu_hardware_translation_passed = all_passed;
    all_passed
}

fn test_storage_geometry(logger: &mut Logger<'_, '_>, results: &mut TestResults) {
    if crate::drivers::storage::tests::run() {
        results.pass(logger, "Block-device geometry and sector validation");
    } else {
        results.fail(logger, "Block-device geometry and sector validation");
    }
}

fn test_gpt_parser(logger: &mut Logger<'_, '_>, results: &mut TestResults) {
    let diagnostic = crate::drivers::storage::gpt::self_test_diagnostic();
    results.gpt_parser_passed = diagnostic == "GPT PASS: primary and backup recovery";

    if results.gpt_parser_passed {
        results.pass(logger, "GPT header, partition and backup recovery");
    } else {
        results.fail(logger, diagnostic);
    }
}

fn print_summary(console: &mut Logger<'_, '_>, results: &TestResults, memory: Option<&MemorySummary>, pcie: Option<&pcie::PcieDmaTopology>) {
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

    if let Some(topology) = pcie {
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

    test_cache_primitives(logger, &mut results);
    let frequency = test_counter_frequency(logger, &mut results);
    test_counter_monotonicity(logger, &mut results);
    test_delay_accuracy(logger, &mut results, frequency);
    test_cpu_topology(logger, &mut results);
    test_percpu_initialization(logger, &mut results);
    test_kernel_layout(logger, &mut results);
    test_storage_geometry(logger, &mut results);
    test_gpt_parser(logger, &mut results);

    let memory_result = test_memory_discovery(logger, &mut results, memory_discovery);

    let (discovery, memory) = match memory_result {
        Some((discovery, summary)) => (Some(discovery), Some(summary)),
        None => (None, None),
    };

    let pcie_topology = match discovery.as_ref() {
        Some(discovery) => match pcie::discover(discovery.fdt_address as usize, discovery.fdt_size) {
            Ok(topology) => Some(topology),
            Err(error) => {
                logger.set_colors(WHITE, BLACK);
                let _ = writeln!(logger, "[INFO] PCIe discovery unavailable: {:?}", error);
                None
            }
        },
        None => None,
    };

    if let Some(discovery) = discovery.as_ref() {
        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "\n[PCIe] Discovering BCM2711 PCIe DMA topology");

        match pcie::discover(discovery.fdt_address as usize, discovery.fdt_size) {
            Ok(topology) => {
                let _ = writeln!(logger, "[INFO] PCIe host: {}", topology.host_compatible);
                let _ = writeln!(logger, "[INFO] PCIe register base: {:#018x}", topology.register_base);

                for (index, range) in topology.dma_ranges().iter().enumerate() {
                    let _ = writeln!(
                        logger,
                        "[INFO] DMA range {}: PCI {:#018x} -> CPU {:#018x}, size {:#018x}",
                        index,
                        range.pci_base,
                        range.cpu_base,
                        range.size
                    );
                }
            }
            Err(error) => {
                let _ = writeln!(logger, "[INFO] PCIe DMA topology unavailable: {:?}", error);
            }
        }
    } else {
        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "[INFO] PCIe discovery skipped: validated FDT unavailable");
    }

    test_exception_vectors(logger, &mut results);

    let buddy_passed = match discovery.as_ref() {
        Some(discovery) => initialize_buddy_allocator(logger, &mut results, discovery),
        None => {
            logger.error("[ERROR] Buddy allocator skipped: memory discovery unavailable");
            false
        }
    };

    let mmu_passed = match (discovery.as_ref(), buddy_passed) {
        (Some(discovery), true) => {
            prepare_mmu(logger, &mut results, discovery)
                && test_mmu_activation_readiness(logger, &mut results, discovery)
                && activate_mmu(logger, &mut results, discovery)
                && test_mmu_hardware_translation(logger, &mut results, discovery)
        }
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