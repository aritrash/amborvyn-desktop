/*
 * Filename: sector.rs
 * Purpose: Defines validated logical block geometry and sector-range calculations.
 */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockGeometryError {
    ZeroBlockSize,
    ZeroBlockCount,
    EmptyBuffer,
    BufferNotBlockAligned,
    OutOfBounds,
    CapacityOverflow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockGeometry {
    logical_block_size: u32,
    block_count: u64,
}

impl BlockGeometry {
    pub const fn new(logical_block_size: u32, block_count: u64) -> Result<Self, BlockGeometryError> {
        if logical_block_size == 0 {
            return Err(BlockGeometryError::ZeroBlockSize);
        }

        if block_count == 0 {
            return Err(BlockGeometryError::ZeroBlockCount);
        }

        Ok(Self { logical_block_size, block_count })
    }

    pub const fn logical_block_size(&self) -> u32 {
        self.logical_block_size
    }

    pub const fn block_count(&self) -> u64 {
        self.block_count
    }

    pub fn capacity_bytes(&self) -> Result<u64, BlockGeometryError> {
        self.block_count.checked_mul(self.logical_block_size as u64).ok_or(BlockGeometryError::CapacityOverflow)
    }

    pub fn byte_offset(&self, lba: u64) -> Result<u64, BlockGeometryError> {
        if lba >= self.block_count {
            return Err(BlockGeometryError::OutOfBounds);
        }

        lba.checked_mul(self.logical_block_size as u64).ok_or(BlockGeometryError::CapacityOverflow)
    }

    pub fn validate_range(&self, lba: u64, block_count: u64) -> Result<(), BlockGeometryError> {
        if block_count == 0 {
            return Err(BlockGeometryError::ZeroBlockCount);
        }

        let end = lba.checked_add(block_count).ok_or(BlockGeometryError::OutOfBounds)?;

        if end > self.block_count {
            return Err(BlockGeometryError::OutOfBounds);
        }

        Ok(())
    }

    pub fn validate_buffer(&self, lba: u64, buffer_length: usize) -> Result<u64, BlockGeometryError> {
        if buffer_length == 0 {
            return Err(BlockGeometryError::EmptyBuffer);
        }

        let block_size = self.logical_block_size as usize;

        if buffer_length % block_size != 0 {
            return Err(BlockGeometryError::BufferNotBlockAligned);
        }

        let block_count = (buffer_length / block_size) as u64;
        self.validate_range(lba, block_count)?;
        Ok(block_count)
    }
}