/*
 * Filename: buddy.rs
 * Purpose: Implements a reservation-aware physical page allocator using the buddy system.
 */

use crate::memory::fdt::MemoryDiscovery;
use crate::memory::map::MemoryRegionType;

pub const PAGE_SIZE: u64 = 4096;
pub const MAX_ORDER: usize = 10;
pub const MAX_PHYSICAL_ADDRESS: u64 = 0x1_0000_0000;

const MAX_PHYSICAL_PAGES: usize = (MAX_PHYSICAL_ADDRESS / PAGE_SIZE) as usize;
const INVALID_ADDRESS: u64 = 0;
const ALLOCATED: u8 = 0x80;
const ORDER_MASK: u8 = 0x0F;

static mut PAGE_METADATA: [u8; MAX_PHYSICAL_PAGES] = [0; MAX_PHYSICAL_PAGES];
static mut FREE_LISTS: [u64; MAX_ORDER + 1] = [INVALID_ADDRESS; MAX_ORDER + 1];
static mut TOTAL_FREE_PAGES: u64 = 0;
static mut INITIALIZED: bool = false;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuddyError {
    AlreadyInitialized,
    InvalidMemoryRegion,
    PhysicalAddressLimitExceeded,
    OverlappingMemoryRegions,
    MetadataConflict,
    NoMemory,
    InvalidAddress,
    InvalidAllocation,
    DoubleFree,
}

#[inline]
fn page_index(address: u64) -> usize {
    (address / PAGE_SIZE) as usize
}

#[inline]
fn block_pages(order: usize) -> u64 {
    1u64 << order
}

#[inline]
fn block_size(order: usize) -> u64 {
    PAGE_SIZE << order
}

#[inline]
fn buddy_address(address: u64, order: usize) -> u64 {
    address ^ block_size(order)
}

#[inline]
fn is_reserved_page(address: u64, discovery: &MemoryDiscovery) -> bool {
    let page_end = address + PAGE_SIZE;

    discovery.reservations.iter().any(|reservation| {
        let reservation_end = reservation.base.saturating_add(reservation.size);
        address < reservation_end && reservation.base < page_end
    })
}

#[inline]
unsafe fn metadata(address: u64) -> u8 {
    unsafe { PAGE_METADATA[page_index(address)] }
}

#[inline]
unsafe fn set_metadata(address: u64, value: u8) {
    unsafe { PAGE_METADATA[page_index(address)] = value };
}

unsafe fn insert_free_block(address: u64, order: usize) {
    let index = page_index(address);
    let head = unsafe { FREE_LISTS[order] };

    unsafe { (address as *mut u64).write(head) };
    unsafe { FREE_LISTS[order] = address };
    unsafe { PAGE_METADATA[index] = order as u8 + 1 };
}

unsafe fn remove_free_block(address: u64, order: usize) -> bool {
    let mut current = unsafe { FREE_LISTS[order] };
    let mut previous = INVALID_ADDRESS;

    while current != INVALID_ADDRESS {
        let next = unsafe { (current as *const u64).read() };

        if current == address {
            if previous == INVALID_ADDRESS {
                unsafe { FREE_LISTS[order] = next };
            } else {
                unsafe { (previous as *mut u64).write(next) };
            }

            unsafe { set_metadata(address, 0) };
            return true;
        }

        previous = current;
        current = next;
    }

    false
}

unsafe fn add_range(mut start: u64, end: u64) -> Result<(), BuddyError> {
    while start < end {
        let remaining_pages = (end - start) / PAGE_SIZE;

        let alignment_order = if start == 0 {
            MAX_ORDER
        } else {
            (start / PAGE_SIZE).trailing_zeros() as usize
        };

        let mut order = alignment_order.min(MAX_ORDER);

        while block_pages(order) > remaining_pages {
            order -= 1;
        }

        if unsafe { metadata(start) } != 0 {
            return Err(BuddyError::MetadataConflict);
        }

        unsafe { insert_free_block(start, order) };
        unsafe { TOTAL_FREE_PAGES += block_pages(order) };

        start += block_size(order);
    }

    Ok(())
}

fn validate_discovery(discovery: &MemoryDiscovery) -> Result<(), BuddyError> {
    let mut regions = [None; 32];

    for (index, region) in discovery.memory.iter()
        .filter(|region| region.region_type == MemoryRegionType::Ram)
        .enumerate()
    {
        if index >= regions.len() {
            return Err(BuddyError::InvalidMemoryRegion);
        }

        let end = region.end().ok_or(BuddyError::InvalidMemoryRegion)?;

        if region.size == 0 || end > MAX_PHYSICAL_ADDRESS {
            return Err(BuddyError::PhysicalAddressLimitExceeded);
        }

        regions[index] = Some(*region);
    }

    for index in 0..regions.len() {
        let Some(first) = regions[index] else {
            continue;
        };

        for second in regions.iter().skip(index + 1).flatten() {
            if first.overlaps(second) {
                return Err(BuddyError::OverlappingMemoryRegions);
            }
        }
    }

    Ok(())
}

pub unsafe fn initialize(discovery: &MemoryDiscovery) -> Result<(), BuddyError> {
    if unsafe { INITIALIZED } {
        return Err(BuddyError::AlreadyInitialized);
    }

    validate_discovery(discovery)?;

    unsafe {
        core::ptr::write_bytes(
            core::ptr::addr_of_mut!(PAGE_METADATA).cast::<u8>(),
            0,
            MAX_PHYSICAL_PAGES,
        );

        core::ptr::write_bytes(
            core::ptr::addr_of_mut!(FREE_LISTS).cast::<u64>(),
            0,
            MAX_ORDER + 1,
        );

        TOTAL_FREE_PAGES = 0;
    }

    for region in discovery.memory.iter()
        .filter(|region| region.region_type == MemoryRegionType::Ram)
    {
        let region_end = region.end().ok_or(BuddyError::InvalidMemoryRegion)?;

        let start = region.base
            .checked_add(PAGE_SIZE - 1)
            .ok_or(BuddyError::InvalidMemoryRegion)?
            & !(PAGE_SIZE - 1);

        let end = region_end & !(PAGE_SIZE - 1);

        let mut run_start = INVALID_ADDRESS;
        let mut address = start;

        while address < end {
            let usable = address != 0 && !is_reserved_page(address, discovery);

            if usable {
                if run_start == INVALID_ADDRESS {
                    run_start = address;
                }
            } else if run_start != INVALID_ADDRESS {
                unsafe { add_range(run_start, address)? };
                run_start = INVALID_ADDRESS;
            }

            address += PAGE_SIZE;
        }

        if run_start != INVALID_ADDRESS {
            unsafe { add_range(run_start, end)? };
        }
    }

    if unsafe { TOTAL_FREE_PAGES } == 0 {
        return Err(BuddyError::NoMemory);
    }

    unsafe { INITIALIZED = true };

    Ok(())
}

pub unsafe fn allocate(order: usize) -> Option<u64> {
    if order > MAX_ORDER || !unsafe { INITIALIZED } {
        return None;
    }

    let mut found_order = order;

    while found_order <= MAX_ORDER
        && unsafe { FREE_LISTS[found_order] } == INVALID_ADDRESS
    {
        found_order += 1;
    }

    if found_order > MAX_ORDER {
        return None;
    }

    let address = unsafe { FREE_LISTS[found_order] };
    let next = unsafe { (address as *const u64).read() };

    unsafe { FREE_LISTS[found_order] = next };
    unsafe { set_metadata(address, 0) };

    while found_order > order {
        found_order -= 1;

        let buddy = address + block_size(found_order);

        unsafe { insert_free_block(buddy, found_order) };
    }

    unsafe {
        set_metadata(address, ALLOCATED | order as u8);
        TOTAL_FREE_PAGES -= block_pages(order);
    }

    Some(address)
}

pub unsafe fn allocate_page() -> Option<u64> {
    unsafe { allocate(0) }
}

pub unsafe fn free(address: u64, order: usize) -> Result<(), BuddyError> {
    if order > MAX_ORDER
        || address == 0
        || address >= MAX_PHYSICAL_ADDRESS
        || address & (block_size(order) - 1) != 0
    {
        return Err(BuddyError::InvalidAddress);
    }

    if !unsafe { INITIALIZED } {
        return Err(BuddyError::InvalidAllocation);
    }

    let state = unsafe { metadata(address) };

    if state == 0 {
        return Err(BuddyError::DoubleFree);
    }

    if state & ALLOCATED == 0 || (state & ORDER_MASK) as usize != order {
        return Err(BuddyError::InvalidAllocation);
    }

    let mut current = address;
    let mut current_order = order;

    unsafe { set_metadata(current, 0) };

    while current_order < MAX_ORDER {
        let buddy = buddy_address(current, current_order);

        if buddy == 0 || buddy >= MAX_PHYSICAL_ADDRESS {
            break;
        }

        if unsafe { metadata(buddy) } != current_order as u8 + 1 {
            break;
        }

        if !unsafe { remove_free_block(buddy, current_order) } {
            break;
        }

        current = current.min(buddy);
        current_order += 1;
    }

    unsafe {
        insert_free_block(current, current_order);
        TOTAL_FREE_PAGES += block_pages(order);
    }

    Ok(())
}

pub unsafe fn free_page(address: u64) -> bool {
    unsafe { free(address, 0).is_ok() }
}

pub unsafe fn free_pages() -> u64 {
    unsafe { TOTAL_FREE_PAGES }
}

pub unsafe fn is_initialized() -> bool {
    unsafe { INITIALIZED }
}

pub unsafe fn allocation_order(address: u64) -> Option<usize> {
    if address == 0
        || address >= MAX_PHYSICAL_ADDRESS
        || address & (PAGE_SIZE - 1) != 0
    {
        return None;
    }

    let state = unsafe { metadata(address) };

    if state & ALLOCATED == 0 {
        return None;
    }

    Some((state & ORDER_MASK) as usize)
}

/*
 * Validates free-list structure, block alignment, metadata and free-page accounting.
 */
pub unsafe fn validate() -> bool {
    if !unsafe { INITIALIZED } {
        return false;
    }

    let mut counted_pages = 0u64;

    for order in 0..=MAX_ORDER {
        let mut current = unsafe { FREE_LISTS[order] };
        let mut traversed = 0usize;

        while current != INVALID_ADDRESS {
            if current >= MAX_PHYSICAL_ADDRESS || current & (block_size(order) - 1) != 0 {
                return false;
            }

            if unsafe { metadata(current) } != order as u8 + 1 {
                return false;
            }

            let next = unsafe { (current as *const u64).read() };

            if next != INVALID_ADDRESS && next >= MAX_PHYSICAL_ADDRESS {
                return false;
            }

            counted_pages += block_pages(order);
            traversed += 1;

            if traversed > MAX_PHYSICAL_PAGES {
                return false;
            }

            current = next;
        }
    }

    counted_pages == unsafe { TOTAL_FREE_PAGES }
}

/*
 * Exercises allocation, splitting, freeing and coalescing without modifying
 * the allocator's final free-page count.
 */
pub unsafe fn run_self_test() -> bool {
    if !unsafe { validate() } {
        return false;
    }

    let initial_free_pages = unsafe { free_pages() };
    let mut allocations = [INVALID_ADDRESS; 4];
    let orders = [0usize, 1, 3, MAX_ORDER];

    for (index, order) in orders.iter().enumerate() {
        let Some(address) = (unsafe { allocate(*order) }) else {
            for previous in (0..index).rev() {
                let _ = unsafe { free(allocations[previous], orders[previous]) };
            }
            return false;
        };

        if address & (block_size(*order) - 1) != 0 {
            let _ = unsafe { free(address, *order) };

            for previous in (0..index).rev() {
                let _ = unsafe { free(allocations[previous], orders[previous]) };
            }

            return false;
        }

        allocations[index] = address;
    }

    if !unsafe { validate() } {
        return false;
    }

    for index in (0..allocations.len()).rev() {
        if unsafe { free(allocations[index], orders[index]) }.is_err() {
            return false;
        }
    }

    unsafe { validate() && free_pages() == initial_free_pages }
}