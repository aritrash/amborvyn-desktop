/*
 * Filename: test_pcie.rs
 * Purpose: Discovers and reports BCM2711 PCIe DMA topology.
 */

use core::fmt::Write;
use crate::console::Logger;
use crate::graphics::text::console::{BLACK, WHITE};
use crate::memory::fdt::MemoryDiscovery;
use crate::platform::bcm2711::pcie;

pub(super) fn run(logger: &mut Logger<'_, '_>, discovery: Option<&MemoryDiscovery>) -> Option<pcie::PcieDmaTopology> {
    let Some(discovery) = discovery else {
        logger.set_colors(WHITE, BLACK);
        let _ = writeln!(logger, "[INFO] PCIe discovery skipped: validated FDT unavailable");
        return None;
    };

    logger.set_colors(WHITE, BLACK);
    let _ = writeln!(logger, "\n[PCIe] Discovering BCM2711 PCIe DMA topology");

    match pcie::discover(discovery.fdt_address as usize, discovery.fdt_size) {
        Ok(topology) => {
            let _ = writeln!(logger, "[INFO] PCIe host: {}", topology.host_compatible);
            let _ = writeln!(logger, "[INFO] PCIe register base: {:#018x}", topology.register_base);

            for (index, range) in topology.dma_ranges().iter().enumerate() {
                let _ = writeln!(logger, "[INFO] DMA range {}: PCI {:#018x} -> CPU {:#018x}, size {:#018x}", index, range.pci_base, range.cpu_base, range.size);
            }

            Some(topology)
        }
        Err(error) => {
            let _ = writeln!(logger, "[INFO] PCIe DMA topology unavailable: {:?}", error);
            None
        }
    }
}