/*
 * Filename: tests.rs
 * Purpose: Validates block-device geometry and logical-sector boundary handling.
 */

use crate::drivers::storage::{BlockGeometry, BlockGeometryError};

pub fn run() -> bool {
    let geometry = match BlockGeometry::new(512, 131_072) {
        Ok(geometry) => geometry,
        Err(_) => return false,
    };

    if geometry.logical_block_size() != 512 || geometry.block_count() != 131_072 {
        return false;
    }

    if geometry.capacity_bytes() != Ok(67_108_864) {
        return false;
    }

    if geometry.byte_offset(100) != Ok(51_200) {
        return false;
    }

    if geometry.validate_range(0, 1).is_err() || geometry.validate_range(131_071, 1).is_err() {
        return false;
    }

    if geometry.validate_range(131_071, 2) != Err(BlockGeometryError::OutOfBounds) {
        return false;
    }

    if geometry.validate_buffer(0, 512) != Ok(1) || geometry.validate_buffer(10, 4096) != Ok(8) {
        return false;
    }

    if geometry.validate_buffer(0, 513) != Err(BlockGeometryError::BufferNotBlockAligned) {
        return false;
    }

    if geometry.validate_buffer(0, 0) != Err(BlockGeometryError::EmptyBuffer) {
        return false;
    }

    if BlockGeometry::new(0, 100) != Err(BlockGeometryError::ZeroBlockSize) {
        return false;
    }

    if BlockGeometry::new(512, 0) != Err(BlockGeometryError::ZeroBlockCount) {
        return false;
    }

    true
}