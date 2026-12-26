/*
 * Filename: test_mmu.rs
 * Purpose: Tests MMU preparation, activation readiness, activation and hardware translation.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, WHITE, YELLOW};
use crate::memory::fdt::MemoryDiscovery;
use crate::memory::layout;
use super::TestResults;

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

    if kernel.text_start < kernel.text_end {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: kernel text", kernel.text_start);
    } else {
        results.fail(logger, "MMU hardware translation: kernel text section unavailable");
        all_passed = false;
    }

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

    if let Some(reservation) = discovery.reservations.iter().find(|reservation| matches!(&reservation.reason, crate::memory::reservations::ReservationReason::Framebuffer)) {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: framebuffer", reservation.base);
    } else {
        results.fail(logger, "MMU hardware translation: framebuffer reservation unavailable");
        all_passed = false;
    }

    if let Some(reservation) = discovery.reservations.iter().find(|reservation| matches!(&reservation.reason, crate::memory::reservations::ReservationReason::DeviceTree)) {
        all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: FDT", reservation.base);
    } else {
        results.fail(logger, "MMU hardware translation: FDT reservation unavailable");
        all_passed = false;
    }

    all_passed &= test_mmu_hardware_address(logger, results, "MMU hardware translation: peripheral aperture", crate::platform::PERIPHERAL_BASE);
    results.mmu_hardware_translation_passed = all_passed;
    all_passed
}

pub(super) fn run(logger: &mut Logger<'_, '_>, results: &mut TestResults, discovery: &MemoryDiscovery) -> bool {
    prepare_mmu(logger, results, discovery)
        && test_mmu_activation_readiness(logger, results, discovery)
        && activate_mmu(logger, results, discovery)
        && test_mmu_hardware_translation(logger, results, discovery)
}