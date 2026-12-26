/*
 * Filename: mod.rs
 * Purpose: Coordinates initial AArch64 translation-table construction and configuration.
 */

mod attributes;
mod descriptors;
mod registers;
mod tables;
mod tlb;

pub use descriptors::PagePermissions;

/// Constructs and validates the initial translation tables, then configures
/// the translation registers without enabling the MMU.
pub fn prepare(discovery: &crate::memory::fdt::MemoryDiscovery) -> bool {
    if !tables::initialize(discovery) {
        return false;
    }

    if !tables::validate(discovery) {
        return false;
    }

    let root = tables::root_address();

    if registers::configure(root).is_err() {
        return false;
    }

    tlb::invalidate_all();

    true
}

/// Enables stage-1 address translation.
/// This must only be called after all required mappings have been validated.
pub fn activate() -> bool {
    registers::enable_translation().is_ok()
}

/// Maps a page in the normal write-back memory attribute.
pub fn map_page(virtual_address: u64, physical_address: u64, permissions: PagePermissions) -> bool {
    tables::map_page(virtual_address, physical_address, permissions)
}

/// Removes a previously installed page mapping.
pub fn unmap_page(virtual_address: u64) -> bool {
    tables::unmap_page(virtual_address)
}

/// Returns the physical address corresponding to a virtual address.
pub fn translate_address(virtual_address: u64) -> Option<u64> {
    tables::translate_address(virtual_address)
}

/// Verifies that the translation tables and EL1 registers are ready for activation.
pub fn activation_ready(discovery: &crate::memory::fdt::MemoryDiscovery) -> bool {
    let root = tables::root_address();
    tables::validate(discovery) && registers::activation_ready(root)
}

/// Performs a hardware-backed EL1 stage-1 address translation.
pub fn hardware_translate(virtual_address: u64) -> Option<u64> {
    registers::hardware_translate(virtual_address)
}

/// Maps a page using the Device-nGnRnE memory attribute.
pub fn map_device_page(virtual_address: u64, physical_address: u64) -> bool {
    tables::map_device_page(virtual_address, physical_address)
}