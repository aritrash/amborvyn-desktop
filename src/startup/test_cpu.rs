/*
 * Filename: test_cpu.rs
 * Purpose: Tests CPU topology discovery and per-CPU initialization.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, WHITE, YELLOW};
use crate::arch::aarch64::{cpu, percpu};
use super::TestResults;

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

pub(super) fn run(logger: &mut Logger<'_, '_>, results: &mut TestResults) {
    test_cpu_topology(logger, results);
    test_percpu_initialization(logger, results);
}