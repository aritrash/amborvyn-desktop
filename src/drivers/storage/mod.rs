/*
 * Filename: mod.rs
 * Purpose: Exposes the generic block-device and logical-sector interfaces.
 */

pub mod block;
pub mod gpt;
pub mod sector;
pub mod tests;

pub use block::{BlockDevice, BlockDeviceError};
pub use sector::{BlockGeometry, BlockGeometryError};