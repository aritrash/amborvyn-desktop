/*
 * Filename: test_pcie.rs
 * Purpose: Runs BCM2711 PCIe host initialization, DMA topology validation,
 *          inbound/outbound window configuration and VL805 endpoint discovery.
 */

use core::fmt::Write;

use crate::console::Logger;
use crate::graphics::text::console::{BLACK, GREEN, WHITE, YELLOW};
use crate::drivers::pci::config::{Bdf, PciConfig};
use crate::drivers::pci::enumeration::probe_vl805;
use crate::platform::bcm2711::pcie::PcieDmaTopology;
use crate::platform::bcm2711::pcie_host::{PcieHost, PcieHostError};

use super::TestResults;

const PCIE_LINK_TIMEOUT_US: u64 = 2_000_000;

const PCIE_STATUS_OFFSET: usize = 0x4068;
const PCIE_REVISION_OFFSET: usize = 0x406C;
const PCIE_MISC_CONTROL_OFFSET: usize = 0x4008;
const PCIE_HARD_DEBUG_OFFSET: usize = 0x4204;
const PCIE_RESET_CONTROL_OFFSET: usize = 0x9210;

fn capture_register(host: &PcieHost, offset: usize, value: &mut u32, valid: &mut bool) {
    match host.read_register(offset) {
        Ok(register_value) => {
            *value = register_value;
            *valid = true;
        }
        Err(_) => {
            *value = 0;
            *valid = false;
        }
    }
}

fn describe_host_error(error: PcieHostError) -> &'static str {
    match error {
        PcieHostError::NotRootComplex => "PCIe controller is not in root-complex mode",
        PcieHostError::LinkTimeout => "PCIe PHY/data link training timed out",
        PcieHostError::TimerUnavailable => "Architectural generic timer is unavailable",
        PcieHostError::InvalidDmaTopology => "PCIe DMA topology is invalid",
        PcieHostError::InvalidScbSize => "PCIe SCB memory-controller size is invalid",
        PcieHostError::InvalidScbEncoding => "PCIe SCB size cannot be represented by hardware",
        PcieHostError::InboundWindowMisaligned => "PCIe inbound BAR2 offset is not aligned to its window size",
        PcieHostError::UnsupportedInboundWindowSize => "PCIe inbound BAR2 size is unsupported",
        PcieHostError::PcieOffsetInRestrictedRange => "PCIe inbound offset falls in the restricted 2-4 GiB range",
        PcieHostError::EndpointNotInReset => "PCIe endpoint must remain in reset during inbound configuration",
        PcieHostError::Mmio(_) => "PCIe host register MMIO access failed",
        PcieHostError::InvalidOutboundTopology => "PCIe outbound topology is invalid",
        PcieHostError::TooManyOutboundWindows => "PCIe outbound window count exceeds hardware capacity",
        PcieHostError::OutboundWindowMisaligned => "PCIe outbound window is not 1 MiB aligned",
        PcieHostError::UnsupportedOutboundWindow => "PCIe outbound window address or size is unsupported",
        PcieHostError::OutboundWindowOverlap => "PCIe outbound windows overlap",
        PcieHostError::OutboundWindowReadbackFailed => "PCIe outbound window register verification failed",
    }
}

fn record_host_failure(logger: &mut Logger<'_, '_>, results: &mut TestResults, stage: &'static str, error: PcieHostError, test_name: &'static str) -> bool {
    results.pcie_stage = stage;
    results.pcie_diagnostic = describe_host_error(error);
    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] PCIe failure at {}: {:?}", stage, error);
    results.fail(logger, test_name);
    false
}

pub fn run(logger: &mut Logger<'_, '_>, results: &mut TestResults, topology: Option<&PcieDmaTopology>) -> bool {
    results.pcie_stage = "Starting PCIe tests";
    results.pcie_diagnostic = "PCIe initialization in progress";
    results.pcie_raw_id = 0;
    results.pcie_raw_id_valid = false;
    results.pcie_host_status = 0;
    results.pcie_host_status_valid = false;
    results.pcie_revision = 0;
    results.pcie_revision_valid = false;
    results.pcie_misc_control = 0;
    results.pcie_misc_control_valid = false;
    results.pcie_hard_debug = 0;
    results.pcie_hard_debug_valid = false;
    results.pcie_reset_control = 0;
    results.pcie_reset_control_valid = false;
    results.pcie_root_raw_id = 0;
    results.pcie_root_raw_id_valid = false;

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "\n[PCIe] Beginning BCM2711 PCIe subsystem initialization");

    results.pcie_stage = "FDT topology";

    let topology = match topology {
        Some(topology) => topology,
        None => {
            results.pcie_diagnostic = "PCIe DMA topology unavailable";
            results.error(logger, "PCIe DMA topology unavailable");
            return false;
        }
    };

    if topology.register_base == 0 || topology.dma_range_count() == 0 {
        results.pcie_diagnostic = "Invalid PCIe register base or DMA ranges";
        results.fail(logger, "PCIe DMA topology validation");
        return false;
    }

    results.pcie_register_base = topology.register_base;
    results.pcie_register_base_valid = true;

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] PCIe register base: {:#018x}", topology.register_base);
    let _ = writeln!(logger, "[INFO] DMA ranges: {}", topology.dma_range_count());
    let _ = writeln!(logger, "[INFO] Outbound ranges: {}", topology.outbound_range_count());

    let mut dma_valid = true;

    for (index, range) in topology.dma_ranges().iter().enumerate() {
        let translated = topology.cpu_to_pci(range.cpu_base);
        let round_trip = topology.pci_to_cpu(range.pci_base);
        let valid = range.is_valid() && translated == Some(range.pci_base) && round_trip == Some(range.cpu_base);

        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "[INFO] DMA {}: PCI {:#018x} <-> CPU {:#018x} | {} MiB", index, range.pci_base, range.cpu_base, range.size / (1024 * 1024));

        if !valid {
            dma_valid = false;
            let _ = writeln!(logger, "[INFO] DMA range {} translation validation failed", index);
        }
    }

    if dma_valid {
        results.pass(logger, "PCIe DMA topology and address translation");
    } else {
        results.pcie_diagnostic = "PCIe DMA address translation validation failed";
        results.fail(logger, "PCIe DMA topology and address translation");
        return false;
    }

    results.pcie_stage = "Host controller attachment";

    let host = match unsafe { PcieHost::new(topology.register_base) } {
        Ok(host) => host,
        Err(error) => {
            results.pcie_diagnostic = "BCM2711 PCIe host attachment failed";
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] PCIe host attachment error: {:?}", error);
            results.error(logger, "BCM2711 PCIe host attachment");
            return false;
        }
    };

    /*
     * Initialize the bridge and SerDes.
     * This sequence must leave PERST asserted while the controller windows
     * and address translation configuration are programmed.
     */
    results.pcie_stage = "Bridge reset and SerDes initialization";
    results.pcie_diagnostic = "Initializing bridge reset and SerDes";

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "[PCIe] Initializing bridge reset and SerDes");

    if let Err(error) = host.initialize_bridge_reset_and_serdes() {
        return record_host_failure(logger, results, "Bridge reset and SerDes initialization", error, "PCIe bridge reset and SerDes initialization");
    }

    capture_register(&host, PCIE_RESET_CONTROL_OFFSET, &mut results.pcie_reset_control, &mut results.pcie_reset_control_valid);
    capture_register(&host, PCIE_HARD_DEBUG_OFFSET, &mut results.pcie_hard_debug, &mut results.pcie_hard_debug_valid);

    if !results.pcie_reset_control_valid || results.pcie_reset_control & 0x1 == 0 {
        results.pcie_diagnostic = "Endpoint PERST was not asserted after bridge initialization";
        results.pcie_stage = "Bridge reset verification";
        results.fail(logger, "PCIe endpoint reset verification");
        return false;
    }

    results.pcie_stage = "Miscellaneous control configuration";

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "[PCIe] Configuring miscellaneous control");

    match host.configure_misc_control() {
        Ok(value) => {
            results.pcie_misc_control = value;
            results.pcie_misc_control_valid = true;
        }
        Err(error) => {
            return record_host_failure(logger, results, "Miscellaneous control configuration", error, "PCIe miscellaneous control configuration");
        }
    }

    /*
     * Configure inbound BAR windows and SCB address translation while
     * endpoint reset remains asserted.
     */
    results.pcie_stage = "Inbound window configuration";

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "[PCIe] Configuring inbound BAR windows and SCB mapping");

    match host.configure_inbound_windows(topology) {
        Ok(info) => {
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] Inbound PCIe offset: {:#018x}", info.pci_offset);
            let _ = writeln!(logger, "[INFO] Inbound CPU base: {:#018x}", info.cpu_base);
            let _ = writeln!(logger, "[INFO] Inbound window size: {} MiB", info.size / (1024 * 1024));
            let _ = writeln!(logger, "[INFO] SCB total size: {} MiB", info.scb_total_size / (1024 * 1024));
            let _ = writeln!(logger, "[INFO] SCB count: {}", info.scb_count);
            let _ = writeln!(logger, "[INFO] SCB sizes inferred: {}", info.scb_sizes_inferred);
        }
        Err(error) => {
            return record_host_failure(logger, results, "Inbound window configuration", error, "PCIe inbound window configuration");
        }
    }

    /*
     * Configure outbound CPU-to-PCIe apertures. The host implementation
     * validates alignment, overlap and register readback.
     */
    results.pcie_stage = "Outbound window configuration";

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "[PCIe] Configuring outbound PCIe windows");

    match host.configure_outbound_windows(topology) {
        Ok(windows) => {
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] Configured outbound windows: {}", windows.count());

            for window in windows.windows() {
                let _ = writeln!(logger, "[INFO] Outbound {}: PCI {:#018x} | CPU {:#018x}-{:#018x} | {} MiB", window.window_index, window.pci_base, window.cpu_base, window.cpu_limit, window.size / (1024 * 1024));
            }
        }
        Err(error) => {
            return record_host_failure(logger, results, "Outbound window configuration", error, "PCIe outbound window configuration");
        }
    }

    /*
     * Capture the configured controller state before releasing PERST.
     */
    results.pcie_stage = "Configured controller register snapshot";

    capture_register(&host, PCIE_STATUS_OFFSET, &mut results.pcie_host_status, &mut results.pcie_host_status_valid);
    capture_register(&host, PCIE_REVISION_OFFSET, &mut results.pcie_revision, &mut results.pcie_revision_valid);
    capture_register(&host, PCIE_MISC_CONTROL_OFFSET, &mut results.pcie_misc_control, &mut results.pcie_misc_control_valid);
    capture_register(&host, PCIE_HARD_DEBUG_OFFSET, &mut results.pcie_hard_debug, &mut results.pcie_hard_debug_valid);
    capture_register(&host, PCIE_RESET_CONTROL_OFFSET, &mut results.pcie_reset_control, &mut results.pcie_reset_control_valid);

    logger.set_colors(WHITE, BLACK);

    if results.pcie_host_status_valid {
        let _ = writeln!(logger, "[INFO] PCIe status: {:#010x}", results.pcie_host_status);
    } else {
        let _ = writeln!(logger, "[INFO] PCIe status register read failed");
    }

    if results.pcie_revision_valid {
        let _ = writeln!(logger, "[INFO] PCIe revision: {:#010x}", results.pcie_revision);
    } else {
        let _ = writeln!(logger, "[INFO] PCIe revision register read failed");
    }

    if results.pcie_misc_control_valid {
        let _ = writeln!(logger, "[INFO] PCIe miscellaneous control: {:#010x}", results.pcie_misc_control);
    } else {
        let _ = writeln!(logger, "[INFO] PCIe miscellaneous control read failed");
    }

    if results.pcie_hard_debug_valid {
        let _ = writeln!(logger, "[INFO] PCIe SerDes hard debug: {:#010x}", results.pcie_hard_debug);
    } else {
        let _ = writeln!(logger, "[INFO] PCIe SerDes hard debug read failed");
    }

    if results.pcie_reset_control_valid {
        let _ = writeln!(logger, "[INFO] PCIe reset control: {:#010x}", results.pcie_reset_control);
    } else {
        let _ = writeln!(logger, "[INFO] PCIe reset control read failed");
    }

    results.pcie_stage = "Endpoint reset release";

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "[PCIe] Releasing endpoint PERST");

    if let Err(error) = host.release_endpoint_reset() {
        return record_host_failure(logger, results, "Endpoint reset release", error, "PCIe endpoint reset release");
    }

    capture_register(&host, PCIE_RESET_CONTROL_OFFSET, &mut results.pcie_reset_control, &mut results.pcie_reset_control_valid);

    if !results.pcie_reset_control_valid || results.pcie_reset_control & 0x1 != 0 {
        results.pcie_diagnostic = "Endpoint PERST remained asserted after reset release";
        results.pcie_stage = "Endpoint reset release verification";
        results.fail(logger, "PCIe endpoint reset release verification");
        return false;
    }

    /*
     * Link training is now allowed to proceed. Use a time-based bounded
     * wait rather than a CPU-speed-dependent polling iteration count.
     */
    results.pcie_stage = "PCIe link training";
    results.pcie_diagnostic = "Waiting for PCIe PHY and data link";

    logger.set_colors(YELLOW, BLACK);
    let _ = writeln!(logger, "[PCIe] Waiting for link training");

    let host_info = match host.wait_and_inspect_timeout(PCIE_LINK_TIMEOUT_US) {
        Ok(info) => info,
        Err(error) => {
            return record_host_failure(logger, results, "PCIe link training", error, "BCM2711 PCIe root-complex and link state");
        }
    };

    results.pcie_host_status = host_info.link.raw;
    results.pcie_host_status_valid = true;
    results.pcie_revision = host_info.revision;
    results.pcie_revision_valid = true;

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] PCIe revision register: {:#010x}", host_info.revision);
    let _ = writeln!(logger, "[INFO] PCIe status register: {:#010x}", host_info.link.raw);
    let _ = writeln!(logger, "[INFO] Root complex: {}", host_info.link.root_complex);
    let _ = writeln!(logger, "[INFO] PHY link: {}", host_info.link.phy_link_up);
    let _ = writeln!(logger, "[INFO] Data link active: {}", host_info.link.data_link_active);

    if !host_info.link.is_up() {
        results.pcie_diagnostic = "PCIe link is not fully active";
        results.pcie_stage = "PCIe link validation";
        results.fail(logger, "BCM2711 PCIe root-complex and link state");
        return false;
    }

    results.pass(logger, "BCM2711 PCIe root-complex and link state");

    results.pcie_stage = "PCI configuration initialization";

    let config = match unsafe { PciConfig::new(topology.register_base) } {
        Ok(config) => config,
        Err(error) => {
            results.pcie_diagnostic = "PCI configuration-space initialization failed";
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] PCI configuration access error: {:?}", error);
            results.error(logger, "PCI configuration-space initialization");
            return false;
        }
    };

    results.pcie_stage = "Root complex configuration read";

    match config.read_id(Bdf::ROOT_COMPLEX) {
        Ok((vendor, device)) => {
            results.pcie_root_raw_id = ((device as u32) << 16) | vendor as u32;
            results.pcie_root_raw_id_valid = true;
        }
        Err(_) => {
            results.pcie_diagnostic = "Root complex PCI configuration read failed";
            results.fail(logger, "PCIe root complex configuration read");
            return false;
        }
    }

    results.pcie_stage = "VL805 raw ID read";

    let (vendor_id, device_id) = match config.read_id(Bdf::VL805) {
        Ok((vendor, device)) => {
            results.pcie_raw_id = ((device as u32) << 16) | vendor as u32;
            results.pcie_raw_id_valid = true;
            (vendor, device)
        }
        Err(error) => {
            results.pcie_diagnostic = "PCI configuration read failed at VL805 BDF 1:0.0";
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] VL805 PCI ID read error: {:?}", error);
            results.fail(logger, "VIA Labs VL805 PCI ID read");
            return false;
        }
    };

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] VL805 vendor ID: {:#06x}", vendor_id);
    let _ = writeln!(logger, "[INFO] VL805 device ID: {:#06x}", device_id);
    let _ = writeln!(logger, "[INFO] VL805 raw PCI ID: {:#010x}", results.pcie_raw_id);

    results.pcie_stage = "VL805 endpoint identification";

    let device = match probe_vl805(&config) {
        Ok(device) => device,
        Err(error) => {
            results.pcie_diagnostic = "Raw PCI ID did not match expected VL805 vendor/device ID";
            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "[INFO] VL805 endpoint identification error: {:?}", error);
            results.fail(logger, "VIA Labs VL805 endpoint identification");
            return false;
        }
    };

    results.pass(logger, "VIA Labs VL805 endpoint identification");

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "[INFO] PCI BDF: {}:{}:{}", device.bdf.bus, device.bdf.device, device.bdf.function);
    let _ = writeln!(logger, "[INFO] Vendor ID: {:#06x}", device.vendor_id);
    let _ = writeln!(logger, "[INFO] Device ID: {:#06x}", device.device_id);
    let _ = writeln!(logger, "[INFO] Class: {:#04x}:{:#04x}:{:#04x}", device.class_revision.class_code, device.class_revision.subclass, device.class_revision.programming_interface);
    let _ = writeln!(logger, "[INFO] PCI command: {:#06x}", device.command);
    let _ = writeln!(logger, "[INFO] Header type: {:#04x}", device.header_type);
    let _ = writeln!(logger, "[INFO] BAR0 type: {:?}", device.bar0.bar_type);
    let _ = writeln!(logger, "[INFO] BAR0 address: {:#018x}", device.bar0.base_address);
    let _ = writeln!(logger, "[INFO] BAR0 assigned: {}", device.bar0.assigned);
    let _ = writeln!(logger, "[INFO] BAR0 prefetchable: {}", device.bar0.prefetchable);

    results.pcie_stage = "VL805 BAR0 inspection";

    if !device.bar0.assigned {
        results.pcie_diagnostic = "VL805 BAR0 is not assigned";
        results.fail(logger, "VL805 BAR0 assignment");
        return false;
    }

    results.pass(logger, "VL805 BAR0 configuration inspection");
    results.pcie_stage = "Discovery complete";
    results.pcie_diagnostic = "VL805 identified; BAR0 configuration valid";

    logger.set_colors(GREEN, BLACK);
    let _ = writeln!(logger, "[PASS] PCIe subsystem discovery complete");

    true
}