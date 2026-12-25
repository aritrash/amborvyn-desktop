/*
 * Filename: block.rs
 * Purpose: Defines the transport-independent block-device interface.
 */

use crate::drivers::storage::sector::{BlockGeometry, BlockGeometryError};

#[derive(Debug, PartialEq, Eq)]
pub enum BlockDeviceError<E> {
    Geometry(BlockGeometryError),
    Device(E),
}

impl<E> From<BlockGeometryError> for BlockDeviceError<E> {
    fn from(error: BlockGeometryError) -> Self {
        Self::Geometry(error)
    }
}

pub trait BlockDevice {
    type Error;

    fn geometry(&self) -> BlockGeometry;

    fn read_blocks_raw(&mut self, lba: u64, block_count: u64, buffer: &mut [u8]) -> Result<(), Self::Error>;

    fn write_blocks_raw(&mut self, lba: u64, block_count: u64, buffer: &[u8]) -> Result<(), Self::Error>;

    fn flush_raw(&mut self) -> Result<(), Self::Error>;

    fn read_blocks(&mut self, lba: u64, buffer: &mut [u8]) -> Result<(), BlockDeviceError<Self::Error>> {
        let block_count = self.geometry().validate_buffer(lba, buffer.len())?;
        self.read_blocks_raw(lba, block_count, buffer).map_err(BlockDeviceError::Device)
    }

    fn write_blocks(&mut self, lba: u64, buffer: &[u8]) -> Result<(), BlockDeviceError<Self::Error>> {
        let block_count = self.geometry().validate_buffer(lba, buffer.len())?;
        self.write_blocks_raw(lba, block_count, buffer).map_err(BlockDeviceError::Device)
    }

    fn flush(&mut self) -> Result<(), BlockDeviceError<Self::Error>> {
        self.flush_raw().map_err(BlockDeviceError::Device)
    }
}