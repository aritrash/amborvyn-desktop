/*
 * Filename: fdt.rs
 * Purpose: Discovers physical RAM and firmware reservations from the bootloader-provided FDT.
 */

use core::ptr;

use fdt::Fdt;

use crate::memory::map::{MemoryMap, MemoryRegion, MemoryRegionType, MemoryMapError};
use crate::memory::reservations::{MemoryReservation, ReservationMap, ReservationReason, ReservationError};
use crate::platform::bcm2711::mailbox::FramebufferInfo;

const FDT_MAGIC: u32 = 0xD00D_FEED;
const FDT_HEADER_SIZE: usize = 40;

unsafe extern "C" {
    static __kernel_start: u8;
    static __kernel_end: u8;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FdtError {
    NullAddress,
    InvalidHeader,
    InvalidSize,
    InvalidBlob,
    NoMemoryRegions,
    MemoryMap(MemoryMapError),
    ReservationMap(ReservationError),
}

impl From<MemoryMapError> for FdtError {
    fn from(error: MemoryMapError) -> Self {
        Self::MemoryMap(error)
    }
}

impl From<ReservationError> for FdtError {
    fn from(error: ReservationError) -> Self {
        Self::ReservationMap(error)
    }
}

pub struct MemoryDiscovery {
    pub memory: MemoryMap,
    pub reservations: ReservationMap,
    pub total_ram: u64,
    pub fdt_size: usize,
    pub fdt_address: u64,
}

pub fn discover(fdt_address: usize, framebuffer: &FramebufferInfo) -> Result<MemoryDiscovery, FdtError> {
    if fdt_address == 0 {
        return Err(FdtError::NullAddress);
    }

    let pointer = fdt_address as *const u8;

    // The bootloader supplies the FDT address. Read only its fixed-size header first.
    let magic = unsafe { u32::from_be(ptr::read_unaligned(pointer.cast::<u32>())) };
    let total_size = unsafe { u32::from_be(ptr::read_unaligned(pointer.add(4).cast::<u32>())) as usize };

    if magic != FDT_MAGIC {
        return Err(FdtError::InvalidHeader);
    }

    if total_size < FDT_HEADER_SIZE || total_size > isize::MAX as usize {
        return Err(FdtError::InvalidSize);
    }

    let end_address = fdt_address.checked_add(total_size).ok_or(FdtError::InvalidSize)?;

    if end_address <= fdt_address {
        return Err(FdtError::InvalidSize);
    }

    // SAFETY: The boot protocol must guarantee that the supplied FDT address
    // references a readable, contiguous blob of at least its declared size.
    let blob = unsafe { core::slice::from_raw_parts(pointer, total_size) };
    let tree = Fdt::new(blob).map_err(|_| FdtError::InvalidBlob)?;

    let mut memory = MemoryMap::new();
    let mut reservations = ReservationMap::new();
    let mut total_ram = 0u64;

    // Reserve the complete kernel image, including BSS and the boot stack.
    let kernel_start = core::ptr::addr_of!(__kernel_start) as u64;
    let kernel_end = core::ptr::addr_of!(__kernel_end) as u64;
    let kernel_size = kernel_end.checked_sub(kernel_start).ok_or(FdtError::InvalidSize)?;

    let kernel_reservation = MemoryReservation::new(kernel_start, kernel_size, ReservationReason::Kernel);
    reservations.reserve(kernel_reservation)?;

    for region in tree.memory().regions() {
        let base = region.starting_address as usize as u64;
        let size = region.size.ok_or(FdtError::InvalidBlob)? as u64;
        let entry = MemoryRegion::new(base, size, MemoryRegionType::Ram);

        if !entry.is_valid() {
            return Err(FdtError::InvalidBlob);
        }

        total_ram = total_ram.checked_add(entry.size).ok_or(FdtError::InvalidSize)?;
        memory.add_region(entry)?;
    }

    if memory.is_empty() {
        return Err(FdtError::NoMemoryRegions);
    }

    for reservation in tree.memory_reservations() {
        let base = reservation.address() as usize as u64;
        let size = reservation.size() as u64;
        let entry = MemoryReservation::new(base, size, ReservationReason::Firmware);

        if entry.is_valid() {
            reservations.reserve(entry)?;
        }
    }

    // Reserve the FDT blob itself because the kernel may continue referencing it.
    let fdt_reservation = MemoryReservation::new(fdt_address as u64, total_size as u64, ReservationReason::DeviceTree);
    reservations.reserve(fdt_reservation)?;

    // Reserve the framebuffer allocated by the BCM2711 mailbox driver.
    let framebuffer_reservation = MemoryReservation::new(framebuffer.address as u64, framebuffer.size as u64, ReservationReason::Framebuffer);

    if !framebuffer_reservation.is_valid() {
        return Err(FdtError::InvalidSize);
    }

    reservations.reserve(framebuffer_reservation)?;

    // Discover additional firmware-reserved physical memory.
    if let Some(reserved_node) = tree.find_node("/reserved-memory") {
        for child in reserved_node.children() {
            if let Some(regions) = child.reg() {
                for region in regions {
                    let base = region.starting_address as usize as u64;
                    let size = region.size.ok_or(FdtError::InvalidBlob)? as u64;
                    let reservation = MemoryReservation::new(base, size, ReservationReason::Firmware);

                    if reservation.is_valid() {
                        reservations.reserve(reservation)?;
                    }
                }
            }
        }
    }

    // Verify that every reservation range is structurally valid.
    for reservation in reservations.iter() {
        if !reservation.is_valid() {
            return Err(FdtError::InvalidSize);
        }
    }

    // Verify that every discovered RAM region is structurally valid.
    for region in memory.iter() {
        if !region.is_valid() {
            return Err(FdtError::InvalidSize);
        }
    }

    Ok(MemoryDiscovery {
        memory,
        reservations,
        total_ram,
        fdt_address: fdt_address as u64,
        fdt_size: total_size,
    })
}