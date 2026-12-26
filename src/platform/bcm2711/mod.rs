/*
 * Filename: mod.rs
 * Purpose: Exposes BCM2711 SoC-specific drivers and physical memory-map definitions.
 */

pub mod mailbox;
pub mod pcie;
pub mod mmio;
pub mod pcie_host;

// BCM2711 low-peripheral physical address map.
pub const MAIN_PERIPHERAL_BASE: u64 = 0xFC00_0000;
pub const MAIN_PERIPHERAL_END: u64 = 0xFF80_0000;

pub const ARM_LOCAL_PERIPHERAL_BASE: u64 = 0xFF80_0000;
pub const ARM_LOCAL_PERIPHERAL_END: u64 = 0x1_0000_0000;

pub const PERIPHERAL_BASE: u64 = MAIN_PERIPHERAL_BASE;
pub const PERIPHERAL_END: u64 = ARM_LOCAL_PERIPHERAL_END;
pub const PERIPHERAL_SIZE: u64 = PERIPHERAL_END - PERIPHERAL_BASE;

pub const PERIPHERAL_L1_INDEX: usize = (PERIPHERAL_BASE >> 30) as usize;