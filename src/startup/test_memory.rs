/*
 * Filename: test_memory.rs
 * Purpose: Tests kernel layout, FDT memory discovery and buddy allocator initialization.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, WHITE};
use crate::memory::fdt::{FdtError, MemoryDiscovery};
use crate::memory::layout;
use super::{MemorySummary, TestResults};

pub(super) fn test_kernel_layout(console: &mut Logger<'_, '_>, results: &mut TestResults) {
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

pub(super) fn discover(console: &mut Logger<'_, '_>, results: &mut TestResults, discovery: Result<MemoryDiscovery, FdtError>) -> Option<(MemoryDiscovery, MemorySummary)> {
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

pub(super) fn initialize_buddy_allocator(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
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