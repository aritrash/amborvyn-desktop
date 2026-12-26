/*
 * Filename: mmio.rs
 * Purpose: Provides bounded, ordered 32-bit memory-mapped I/O access for
 *          AArch64 platform and device drivers.
 */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmioError {
    InvalidBaseAddress,
    InvalidRegionSize,
    AddressOverflow,
    AddressNotRepresentable,
    UnalignedAccess,
    OutOfBounds,
}

pub struct MmioRegion {
    base: *mut u8,
    length: usize,
}

impl MmioRegion {
    /// Creates an MMIO region over an already mapped device-memory range.
    ///
    /// # Safety
    /// The caller must guarantee that the entire physical range is mapped
    /// into the current address space using appropriate Device memory
    /// attributes and remains valid for the lifetime of this object.
    pub unsafe fn new(base: u64, length: usize) -> Result<Self, MmioError> {
        if base == 0 || base & 3 != 0 {
            return Err(MmioError::InvalidBaseAddress);
        }

        if length < core::mem::size_of::<u32>() {
            return Err(MmioError::InvalidRegionSize);
        }

        let length_u64 = u64::try_from(length).map_err(|_| MmioError::InvalidRegionSize)?;
        base.checked_add(length_u64).ok_or(MmioError::AddressOverflow)?;

        let base = usize::try_from(base).map_err(|_| MmioError::AddressNotRepresentable)?;

        Ok(Self {
            base: base as *mut u8,
            length,
        })
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.length
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.length == 0
    }

    #[inline]
    fn validate_offset(&self, offset: usize) -> Result<(), MmioError> {
        if offset & 3 != 0 {
            return Err(MmioError::UnalignedAccess);
        }

        let end = offset.checked_add(core::mem::size_of::<u32>()).ok_or(MmioError::AddressOverflow)?;

        if end > self.length {
            return Err(MmioError::OutOfBounds);
        }

        Ok(())
    }

    #[inline]
    pub fn read32(&self, offset: usize) -> Result<u32, MmioError> {
        self.validate_offset(offset)?;

        unsafe {
            core::arch::asm!("dsb sy", options(nostack, preserves_flags));
            let value = core::ptr::read_volatile(self.base.add(offset).cast::<u32>());
            core::arch::asm!("dsb sy", options(nostack, preserves_flags));
            Ok(value)
        }
    }

    #[inline]
    pub fn write32(&self, offset: usize, value: u32) -> Result<(), MmioError> {
        self.validate_offset(offset)?;

        unsafe {
            core::arch::asm!("dsb sy", options(nostack, preserves_flags));
            core::ptr::write_volatile(self.base.add(offset).cast::<u32>(), value);
            core::arch::asm!("dsb sy", options(nostack, preserves_flags));
        }

        Ok(())
    }

    #[inline]
    pub fn update32(&self, offset: usize, clear_mask: u32, set_mask: u32) -> Result<u32, MmioError> {
        let value = self.read32(offset)?;
        let updated = (value & !clear_mask) | set_mask;
        self.write32(offset, updated)?;
        Ok(updated)
    }
}