/*
 * Filename: tables.rs
 * Purpose: Builds and validates identity-mapped AArch64 translation tables for the Raspberry Pi 4.
 */

use super::attributes::{ATTR_DEVICE_NGNRNE, ATTR_NORMAL_NC, ATTR_NORMAL_WB};
use super::descriptors::{self, L2_BLOCK_SIZE, PAGE_SIZE};
use crate::memory::fdt::MemoryDiscovery;
use crate::memory::layout::KernelLayout;
use crate::memory::map::MemoryRegionType;
use crate::memory::reservations::ReservationReason;

const TABLE_ENTRIES: usize = 512;
const ADDRESS_SPACE_SIZE: u64 = 1 << 39;
const INITIAL_L1_REGIONS: usize = 4;
const MAX_L3_TABLES: usize = 128;
const TEST_VIRTUAL_ADDRESS: u64 = 0x1_0000_0000;

#[repr(C, align(4096))]
struct TranslationTable {
    entries: [u64; TABLE_ENTRIES],
}

const EMPTY_TABLE: TranslationTable = TranslationTable {
    entries: [0; TABLE_ENTRIES],
};

static mut L1_TABLE: TranslationTable = EMPTY_TABLE;
static mut L2_TABLES: [TranslationTable; INITIAL_L1_REGIONS] = [EMPTY_TABLE; INITIAL_L1_REGIONS];
static mut L3_ALLOCATIONS: [u64; MAX_L3_TABLES] = [0; MAX_L3_TABLES];
static mut L3_ALLOCATION_COUNT: usize = 0;

fn l1_index(address: u64) -> usize {
    ((address >> 30) & 0x1FF) as usize
}

fn l2_index(address: u64) -> usize {
    ((address >> 21) & 0x1FF) as usize
}

fn l3_index(address: u64) -> usize {
    ((address >> 12) & 0x1FF) as usize
}

fn align_down(address: u64, alignment: u64) -> u64 {
    address & !(alignment - 1)
}

fn align_up(address: u64, alignment: u64) -> Option<u64> {
    address.checked_add(alignment - 1).map(|value| align_down(value, alignment))
}

unsafe fn table_at(address: u64) -> *mut TranslationTable {
    address as *mut TranslationTable
}

unsafe fn allocate_table() -> Option<u64> {
    let address = unsafe { crate::memory::buddy::allocate_page()? };
    if address & (PAGE_SIZE - 1) != 0 {
        unsafe { crate::memory::buddy::free_page(address); }
        return None;
    }
    let count = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(L3_ALLOCATION_COUNT)) };
    if count >= MAX_L3_TABLES {
        unsafe { crate::memory::buddy::free_page(address); }
        return None;
    }
    unsafe {
        core::ptr::write_bytes(address as *mut u8, 0, PAGE_SIZE as usize);
        core::ptr::write_volatile(core::ptr::addr_of_mut!(L3_ALLOCATIONS[count]), address);
        core::ptr::write_volatile(core::ptr::addr_of_mut!(L3_ALLOCATION_COUNT), count + 1);
    }
    Some(address)
}

unsafe fn static_l2_table(index: usize) -> Option<*mut TranslationTable> {
    if index >= INITIAL_L1_REGIONS {
        return None;
    }
    Some(unsafe { core::ptr::addr_of_mut!(L2_TABLES[index]) })
}

unsafe fn l2_table_for(address: u64) -> Option<*mut TranslationTable> {
    let index = l1_index(address);
    let root = unsafe { core::ptr::addr_of_mut!(L1_TABLE) };
    let entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*root).entries[index])) };
    if entry & 0b11 != 0b11 {
        return None;
    }
    Some(unsafe { table_at(entry & descriptors::OUTPUT_ADDRESS_MASK) })
}

unsafe fn ensure_l3_table(address: u64) -> Option<*mut TranslationTable> {
    let l2 = unsafe { l2_table_for(address)? };
    let slot = unsafe { core::ptr::addr_of_mut!((*l2).entries[l2_index(address)]) };
    let entry = unsafe { core::ptr::read_volatile(slot) };
    if entry & 0b11 == 0b11 {
        return Some(unsafe { table_at(entry & descriptors::OUTPUT_ADDRESS_MASK) });
    }
    let table_address = unsafe { allocate_table()? };
    let table = unsafe { table_at(table_address) };
    if entry & 1 != 0 {
        let block_base = align_down(address, L2_BLOCK_SIZE);
        let flags = entry & !descriptors::L2_BLOCK_ADDRESS_MASK;
        for index in 0..TABLE_ENTRIES {
            let page_address = block_base + index as u64 * PAGE_SIZE;
            unsafe {
                core::ptr::write_volatile(
                    core::ptr::addr_of_mut!((*table).entries[index]),
                    (page_address & descriptors::OUTPUT_ADDRESS_MASK) | flags | 0b11,
                );
            }
        }
    }
    unsafe {
        core::ptr::write_volatile(slot, descriptors::table_descriptor(table_address));
    }
    Some(table)
}

unsafe fn set_page_mapping(
    virtual_address: u64,
    physical_address: u64,
    attribute: u64,
    permissions: descriptors::PagePermissions,
    replace: bool,
) -> bool {
    if virtual_address >= ADDRESS_SPACE_SIZE
        || virtual_address & (PAGE_SIZE - 1) != 0
        || physical_address & (PAGE_SIZE - 1) != 0
        || physical_address & !descriptors::OUTPUT_ADDRESS_MASK != 0
    {
        return false;
    }
    let Some(l3) = (unsafe { ensure_l3_table(virtual_address) }) else {
        return false;
    };
    let slot = unsafe { core::ptr::addr_of_mut!((*l3).entries[l3_index(virtual_address)]) };
    let old = unsafe { core::ptr::read_volatile(slot) };
    if old != 0 && !replace {
        return false;
    }
    let descriptor = descriptors::page_descriptor(physical_address, attribute, permissions);
    unsafe { core::ptr::write_volatile(slot, descriptor); }
    true
}

unsafe fn map_ram_region(base: u64, size: u64) -> bool {
    let Some(end) = base.checked_add(size) else { return false; };
    if size == 0 || end > ADDRESS_SPACE_SIZE {
        return false;
    }
    let mut cursor = base;
    while cursor < end {
        let remaining = end - cursor;
        if cursor & (L2_BLOCK_SIZE - 1) == 0 && remaining >= L2_BLOCK_SIZE {
            let Some(l2) = (unsafe { l2_table_for(cursor) }) else { return false; };
            let slot = unsafe { core::ptr::addr_of_mut!((*l2).entries[l2_index(cursor)]) };
            let old = unsafe { core::ptr::read_volatile(slot) };
            if old != 0 {
                return false;
            }
            unsafe {
                core::ptr::write_volatile(
                    slot,
                    descriptors::l2_block(cursor, ATTR_NORMAL_WB, descriptors::PagePermissions::KernelReadWrite),
                );
            }
            cursor += L2_BLOCK_SIZE;
        } else {
            let page = align_down(cursor, PAGE_SIZE);
            if !unsafe {
                set_page_mapping(
                    page,
                    page,
                    ATTR_NORMAL_WB,
                    descriptors::PagePermissions::KernelReadWrite,
                    false,
                )
            } {
                return false;
            }
            cursor = page + PAGE_SIZE;
        }
    }
    true
}

unsafe fn map_special_range(
    base: u64,
    size: u64,
    attribute: u64,
    permissions: descriptors::PagePermissions,
) -> bool {
    let Some(end) = base.checked_add(size) else { return false; };
    let Some(aligned_end) = align_up(end, PAGE_SIZE) else { return false; };
    let start = align_down(base, PAGE_SIZE);
    if aligned_end > ADDRESS_SPACE_SIZE || aligned_end <= start {
        return false;
    }
    let mut address = start;
    while address < aligned_end {
        if !unsafe { set_page_mapping(address, address, attribute, permissions, true) } {
            return false;
        }
        address += PAGE_SIZE;
    }
    true
}

fn kernel_permissions(address: u64, layout: &KernelLayout) -> descriptors::PagePermissions {
    if address >= layout.text_start && address < layout.text_end {
        descriptors::PagePermissions::KernelReadOnlyExecute
    } else if address >= layout.rodata_start && address < layout.rodata_end {
        descriptors::PagePermissions::KernelReadOnly
    } else {
        descriptors::PagePermissions::KernelReadWrite
    }
}

unsafe fn map_peripherals() -> bool {
    let mut address = crate::platform::PERIPHERAL_BASE;
    while address < crate::platform::PERIPHERAL_END {
        let Some(l2) = (unsafe { l2_table_for(address) }) else { return false; };
        let slot = unsafe { core::ptr::addr_of_mut!((*l2).entries[l2_index(address)]) };
        let old = unsafe { core::ptr::read_volatile(slot) };
        if old != 0 {
            return false;
        }
        unsafe {
            core::ptr::write_volatile(
                slot,
                descriptors::l2_block(
                    address,
                    ATTR_DEVICE_NGNRNE,
                    descriptors::PagePermissions::KernelReadWrite,
                ),
            );
        }
        address += L2_BLOCK_SIZE;
    }
    true
}

pub fn initialize(discovery: &MemoryDiscovery) -> bool {
    unsafe {
        let root = core::ptr::addr_of_mut!(L1_TABLE);
        core::ptr::write_bytes(root, 0, 1);
        core::ptr::write_bytes(core::ptr::addr_of_mut!(L2_TABLES) as *mut TranslationTable, 0, INITIAL_L1_REGIONS);
        core::ptr::write_volatile(core::ptr::addr_of_mut!(L3_ALLOCATION_COUNT), 0);

        for index in 0..INITIAL_L1_REGIONS {
            let table = static_l2_table(index).unwrap();
            let address = table as u64;
            if address & 0xFFF != 0 {
                return false;
            }
            core::ptr::write_volatile(
                core::ptr::addr_of_mut!((*root).entries[index]),
                descriptors::table_descriptor(address),
            );
        }

        for region in discovery.memory.iter() {
            if region.region_type != MemoryRegionType::Ram || !region.is_valid() {
                continue;
            }
            if !map_ram_region(region.base, region.size) {
                return false;
            }
        }

        if !map_peripherals() {
            return false;
        }

        let layout = crate::memory::layout::current();
        if !crate::memory::layout::validate(&layout) {
            return false;
        }

        let kernel_start = align_down(layout.start, PAGE_SIZE);
        let Some(kernel_end) = align_up(layout.end, PAGE_SIZE) else { return false; };
        let mut address = kernel_start;
        while address < kernel_end {
            if !set_page_mapping(address, address, ATTR_NORMAL_WB, kernel_permissions(address, &layout), true) {
                return false;
            }
            address += PAGE_SIZE;
        }

        let mut framebuffer_found = false;
        let mut fdt_found = false;
        for reservation in discovery.reservations.iter() {
            match reservation.reason {
                ReservationReason::Framebuffer => {
                    framebuffer_found = true;
                    if !map_special_range(
                        reservation.base,
                        reservation.size,
                        ATTR_NORMAL_NC,
                        descriptors::PagePermissions::KernelReadWrite,
                    ) {
                        return false;
                    }
                }
                ReservationReason::DeviceTree => {
                    fdt_found = true;
                    if !map_special_range(
                        reservation.base,
                        reservation.size,
                        ATTR_NORMAL_WB,
                        descriptors::PagePermissions::KernelReadOnly,
                    ) {
                        return false;
                    }
                }
                _ => {}
            }
        }

        if !framebuffer_found || !fdt_found {
            return false;
        }
    }
    true
}

/// Returns the effective leaf descriptor for a virtual address.
fn leaf_descriptor(virtual_address: u64) -> Option<u64> {
    if virtual_address >= ADDRESS_SPACE_SIZE {
        return None;
    }

    unsafe {
        let root = core::ptr::addr_of!(L1_TABLE);
        let l1_entry = core::ptr::read_volatile(core::ptr::addr_of!((*root).entries[l1_index(virtual_address)]));

        if l1_entry & 1 == 0 {
            return None;
        }

        if l1_entry & 0b11 == 0b01 {
            return Some(l1_entry);
        }

        if l1_entry & 0b11 != 0b11 {
            return None;
        }

        let l2 = table_at(l1_entry & descriptors::OUTPUT_ADDRESS_MASK);
        let l2_entry = core::ptr::read_volatile(core::ptr::addr_of!((*l2).entries[l2_index(virtual_address)]));

        if l2_entry & 1 == 0 {
            return None;
        }

        if l2_entry & 0b11 == 0b01 {
            return Some(l2_entry);
        }

        if l2_entry & 0b11 != 0b11 {
            return None;
        }

        let l3 = table_at(l2_entry & descriptors::OUTPUT_ADDRESS_MASK);
        let l3_entry = core::ptr::read_volatile(core::ptr::addr_of!((*l3).entries[l3_index(virtual_address)]));

        if l3_entry & 0b11 != 0b11 {
            return None;
        }

        Some(l3_entry)
    }
}

pub fn validate(discovery: &MemoryDiscovery) -> bool {
    let layout = crate::memory::layout::current();
    if !crate::memory::layout::validate(&layout) {
        return false;
    }

    for region in discovery.memory.iter() {
        if region.region_type != MemoryRegionType::Ram {
            continue;
        }
        let Some(end) = region.base.checked_add(region.size) else { return false; };
        let mut address = align_down(region.base, PAGE_SIZE);
        while address < end {
            if translate_address(address) != Some(address) {
                return false;
            }
            address += PAGE_SIZE;
        }
    }

    let mut address = align_down(layout.start, PAGE_SIZE);
    let Some(kernel_end) = align_up(layout.end, PAGE_SIZE) else { return false; };
    while address < kernel_end {
        let Some(l3) = (unsafe { l2_table_for(address) }) else { return false; };
        let entry = unsafe {
            let l2_entry = core::ptr::read_volatile(core::ptr::addr_of!((*l3).entries[l2_index(address)]));
            if l2_entry & 0b11 != 0b11 { return false; }
            let table = table_at(l2_entry & descriptors::OUTPUT_ADDRESS_MASK);
            core::ptr::read_volatile(core::ptr::addr_of!((*table).entries[l3_index(address)]))
        };
        let expected = descriptors::page_descriptor(address, ATTR_NORMAL_WB, kernel_permissions(address, &layout));
        if entry != expected {
            return false;
        }
        address += PAGE_SIZE;
    }

    for reservation in discovery.reservations.iter() {
        match reservation.reason {
            ReservationReason::Framebuffer => {
                let mut page = align_down(reservation.base, PAGE_SIZE);
                let Some(end) = align_up(reservation.base + reservation.size, PAGE_SIZE) else { return false; };
                while page < end {
                    let Some(l3) = (unsafe { l2_table_for(page) }) else { return false; };
                    let l2_entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*l3).entries[l2_index(page)])) };
                    if l2_entry & 0b11 != 0b11 { return false; }
                    let table = unsafe { table_at(l2_entry & descriptors::OUTPUT_ADDRESS_MASK) };
                    let entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*table).entries[l3_index(page)])) };
                    if (entry >> 2) & 0b111 != ATTR_NORMAL_NC {
                        return false;
                    }
                    page += PAGE_SIZE;
                }
            }
            ReservationReason::DeviceTree => {
                let mut page = align_down(reservation.base, PAGE_SIZE);
                let Some(end) = align_up(reservation.base + reservation.size, PAGE_SIZE) else { return false; };
                while page < end {
                    let Some(l3) = (unsafe { l2_table_for(page) }) else { return false; };
                    let l2_entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*l3).entries[l2_index(page)])) };
                    if l2_entry & 0b11 != 0b11 { return false; }
                    let table = unsafe { table_at(l2_entry & descriptors::OUTPUT_ADDRESS_MASK) };
                    let entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*table).entries[l3_index(page)])) };
                    if (entry >> 2) & 0b111 != ATTR_NORMAL_WB || entry & (1 << 7) == 0 {
                        return false;
                    }
                    page += PAGE_SIZE;
                }
            }
            _ => {}
        }
    }

    let mut device = crate::platform::PERIPHERAL_BASE;
    while device < crate::platform::PERIPHERAL_END {
        if translate_address(device) != Some(device) {
            return false;
        }
        let Some(l2) = (unsafe { l2_table_for(device) }) else { return false; };
        let entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*l2).entries[l2_index(device)])) };
        if (entry >> 2) & 0b111 != ATTR_DEVICE_NGNRNE || entry & (1 << 53) == 0 || entry & (1 << 54) == 0 {
            return false;
        }
        device += L2_BLOCK_SIZE;
    }

    true
}

pub fn root_address() -> u64 {
    core::ptr::addr_of!(L1_TABLE) as u64
}

pub fn map_page(
    virtual_address: u64,
    physical_address: u64,
    permissions: descriptors::PagePermissions,
) -> bool {
    if virtual_address < 0x1_0000_0000 {
        return false;
    }
    let result = unsafe {
        set_page_mapping(virtual_address, physical_address, ATTR_NORMAL_WB, permissions, false)
    };
    if result {
        super::tlb::invalidate_all();
    }
    result
}

pub fn map_test_page(physical_address: u64) -> bool {
    map_page(TEST_VIRTUAL_ADDRESS, physical_address, descriptors::PagePermissions::KernelReadWrite)
}

pub fn unmap_test_page() -> bool {
    unmap_page(TEST_VIRTUAL_ADDRESS)
}

pub const fn test_virtual_address() -> u64 {
    TEST_VIRTUAL_ADDRESS
}

pub fn translate_address(virtual_address: u64) -> Option<u64> {
    if virtual_address >= ADDRESS_SPACE_SIZE {
        return None;
    }
    unsafe {
        let root = core::ptr::addr_of!(L1_TABLE);
        let l1_entry = core::ptr::read_volatile(core::ptr::addr_of!((*root).entries[l1_index(virtual_address)]));
        if l1_entry & 1 == 0 {
            return None;
        }
        if l1_entry & 0b11 == 0b01 {
            return Some((l1_entry & descriptors::L1_BLOCK_ADDRESS_MASK) | (virtual_address & ((1 << 30) - 1)));
        }
        let l2 = table_at(l1_entry & descriptors::OUTPUT_ADDRESS_MASK);
        let l2_entry = core::ptr::read_volatile(core::ptr::addr_of!((*l2).entries[l2_index(virtual_address)]));
        if l2_entry & 1 == 0 {
            return None;
        }
        if l2_entry & 0b11 == 0b01 {
            return Some((l2_entry & descriptors::L2_BLOCK_ADDRESS_MASK) | (virtual_address & (L2_BLOCK_SIZE - 1)));
        }
        let l3 = table_at(l2_entry & descriptors::OUTPUT_ADDRESS_MASK);
        let l3_entry = core::ptr::read_volatile(core::ptr::addr_of!((*l3).entries[l3_index(virtual_address)]));
        if l3_entry & 0b11 != 0b11 {
            return None;
        }
        Some((l3_entry & descriptors::OUTPUT_ADDRESS_MASK) | (virtual_address & (PAGE_SIZE - 1)))
    }
}

pub fn unmap_page(virtual_address: u64) -> bool {
    if virtual_address < 0x1_0000_0000 || virtual_address & (PAGE_SIZE - 1) != 0 {
        return false;
    }
    let Some(l2) = (unsafe { l2_table_for(virtual_address) }) else { return false; };
    let l2_entry = unsafe { core::ptr::read_volatile(core::ptr::addr_of!((*l2).entries[l2_index(virtual_address)])) };
    if l2_entry & 0b11 != 0b11 {
        return false;
    }
    let l3 = unsafe { table_at(l2_entry & descriptors::OUTPUT_ADDRESS_MASK) };
    let slot = unsafe { core::ptr::addr_of_mut!((*l3).entries[l3_index(virtual_address)]) };
    if unsafe { core::ptr::read_volatile(slot) } == 0 {
        return false;
    }
    unsafe { core::ptr::write_volatile(slot, 0); }
    super::tlb::invalidate_all();
    true
}