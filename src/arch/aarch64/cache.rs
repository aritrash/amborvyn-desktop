/*
 * Filename: cache.rs
 * Purpose: Provides AArch64 data-cache maintenance primitives for DMA operations.
 */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CacheError {
    AddressRangeOverflow,
}

#[derive(Clone, Copy)]
enum CacheOperation {
    Clean,
    Invalidate,
    CleanInvalidate,
}

#[derive(Clone, Copy)]
struct CacheRange {
    start: usize,
    end: usize,
}

pub fn data_cache_line_size() -> usize {
    let ctr: u64;
    unsafe {
        core::arch::asm!("mrs {}, CTR_EL0", out(reg) ctr, options(nomem, nostack, preserves_flags));
    }

    let dminline = ((ctr >> 16) & 0xF) as u32;
    4usize << dminline
}

fn cache_range(address: *const u8, length: usize) -> Result<Option<CacheRange>, CacheError> {
    if length == 0 {
        return Ok(None);
    }

    let line_size = data_cache_line_size();
    let mask = line_size - 1;
    let start = (address as usize) & !mask;
    let end = (address as usize).checked_add(length).ok_or(CacheError::AddressRangeOverflow)?;
    let aligned_end = end.checked_add(mask).ok_or(CacheError::AddressRangeOverflow)? & !mask;

    Ok(Some(CacheRange { start, end: aligned_end }))
}

unsafe fn maintain(address: *const u8, length: usize, operation: CacheOperation) -> Result<(), CacheError> {
    let Some(range) = cache_range(address, length)? else {
        return Ok(());
    };

    unsafe {
        core::arch::asm!("dsb sy", options(nostack, preserves_flags));
    }

    let mut current = range.start;

    while current < range.end {
        match operation {
            CacheOperation::Clean => unsafe {
                core::arch::asm!("dc cvac, {}", in(reg) current, options(nostack, preserves_flags));
            },
            CacheOperation::Invalidate => unsafe {
                core::arch::asm!("dc ivac, {}", in(reg) current, options(nostack, preserves_flags));
            },
            CacheOperation::CleanInvalidate => unsafe {
                core::arch::asm!("dc civac, {}", in(reg) current, options(nostack, preserves_flags));
            },
        }

        current += data_cache_line_size();
    }

    unsafe {
        core::arch::asm!("dsb sy", options(nostack, preserves_flags));
    }

    Ok(())
}

/// Cleans CPU cache lines to the Point of Coherency.
///
/// # Safety
/// The supplied range must refer to valid, mapped memory.
pub unsafe fn clean_to_poc(address: *const u8, length: usize) -> Result<(), CacheError> {
    unsafe { maintain(address, length, CacheOperation::Clean) }
}

/// Invalidates CPU cache lines to the Point of Coherency.
///
/// # Safety
/// The device must have finished writing to this memory, and the CPU must
/// not have dirty data in the affected cache lines.
pub unsafe fn invalidate_to_poc(address: *const u8, length: usize) -> Result<(), CacheError> {
    unsafe { maintain(address, length, CacheOperation::Invalidate) }
}

/// Cleans and invalidates CPU cache lines to the Point of Coherency.
///
/// # Safety
/// The supplied range must refer to valid, mapped memory. The caller must
/// ensure that no CPU accesses race with the subsequent device operation.
pub unsafe fn clean_invalidate_to_poc(address: *const u8, length: usize) -> Result<(), CacheError> {
    unsafe { maintain(address, length, CacheOperation::CleanInvalidate) }
}