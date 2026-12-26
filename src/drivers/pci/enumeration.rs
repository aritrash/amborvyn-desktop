/*
 * Filename: enumeration.rs
 * Purpose: Identifies and inspects PCI endpoints connected to the BCM2711
 *          PCIe root complex without modifying their configuration space.
 */

use super::config::{Bdf, ConfigError, PciConfig};

pub const VL805_VENDOR_ID: u16 = 0x1106;
pub const VL805_DEVICE_ID: u16 = 0x3483;

pub mod registers {
    pub const VENDOR_DEVICE_ID: usize = 0x00;
    pub const COMMAND_STATUS: usize = 0x04;
    pub const CLASS_REVISION: usize = 0x08;
    pub const HEADER_TYPE: usize = 0x0C;
    pub const BAR0: usize = 0x10;
    pub const BAR1: usize = 0x14;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PciBarType {
    Io,
    Memory32,
    MemoryBelow1MiB,
    Memory64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciBar {
    pub bar_type: PciBarType,
    pub base_address: u64,
    pub raw_low: u32,
    pub raw_high: Option<u32>,
    pub prefetchable: bool,
    pub assigned: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciClassRevision {
    pub revision: u8,
    pub programming_interface: u8,
    pub subclass: u8,
    pub class_code: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PciDeviceInfo {
    pub bdf: Bdf,
    pub vendor_id: u16,
    pub device_id: u16,
    pub command: u16,
    pub status: u16,
    pub class_revision: PciClassRevision,
    pub header_type: u8,
    pub multifunction: bool,
    pub bar0: PciBar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnumerationError {
    Config(ConfigError),
    DeviceAbsent,
    UnexpectedDevice {
        vendor_id: u16,
        device_id: u16,
    },
    UnsupportedHeaderType(u8),
    InvalidBarEncoding(u32),
    MissingBarUpperDword,
}

impl From<ConfigError> for EnumerationError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}

#[inline]
fn decode_bar(
    raw_low: u32,
    raw_high: Option<u32>,
) -> Result<PciBar, EnumerationError> {
    if raw_low == 0xFFFF_FFFF {
        return Err(EnumerationError::InvalidBarEncoding(raw_low));
    }

    if raw_low & 1 != 0 {
        let base_address = (raw_low & !0x3) as u64;

        return Ok(PciBar {
            bar_type: PciBarType::Io,
            base_address,
            raw_low,
            raw_high: None,
            prefetchable: false,
            assigned: base_address != 0,
        });
    }

    let memory_type = (raw_low >> 1) & 0x3;
    let prefetchable = raw_low & (1 << 3) != 0;

    let (bar_type, base_address, raw_high) = match memory_type {
        0 => (
            PciBarType::Memory32,
            (raw_low & !0xF) as u64,
            None,
        ),
        1 => (
            PciBarType::MemoryBelow1MiB,
            (raw_low & !0xF) as u64,
            None,
        ),
        2 => {
            let high = raw_high.ok_or(EnumerationError::MissingBarUpperDword)?;
            let address = ((high as u64) << 32) | ((raw_low & !0xF) as u64);

            (
                PciBarType::Memory64,
                address,
                Some(high),
            )
        }
        _ => return Err(EnumerationError::InvalidBarEncoding(raw_low)),
    };

    Ok(PciBar {
        bar_type,
        base_address,
        raw_low,
        raw_high,
        prefetchable,
        assigned: base_address != 0,
    })
}

/// Inspects a PCI endpoint at the supplied BDF.
///
/// This function only reads configuration space. It does not modify BARs,
/// command registers, bridge settings, or endpoint state.
pub fn inspect_endpoint(
    config: &PciConfig,
    bdf: Bdf,
) -> Result<PciDeviceInfo, EnumerationError> {
    let (vendor_id, device_id) = config.read_id(bdf)?;

    if vendor_id == 0xFFFF || vendor_id == 0x0000 {
        return Err(EnumerationError::DeviceAbsent);
    }

    let (command, status) = config.read_command_status(bdf)?;

    let (revision, programming_interface, subclass, class_code) =
        config.read_class_revision(bdf)?;

    let header_register = config.read32(bdf, registers::HEADER_TYPE)?;
    let header_byte = (header_register >> 16) as u8;
    let header_type = header_byte & 0x7F;
    let multifunction = header_byte & 0x80 != 0;

    if header_type != 0 {
        return Err(EnumerationError::UnsupportedHeaderType(header_type));
    }

    let raw_bar0 = config.read32(bdf, registers::BAR0)?;

    let raw_bar1 = if raw_bar0 & 1 == 0 && ((raw_bar0 >> 1) & 0x3) == 2 {
        Some(config.read32(bdf, registers::BAR1)?)
    } else {
        None
    };

    let bar0 = decode_bar(raw_bar0, raw_bar1)?;

    Ok(PciDeviceInfo {
        bdf,
        vendor_id,
        device_id,
        command,
        status,
        class_revision: PciClassRevision {
            revision,
            programming_interface,
            subclass,
            class_code,
        },
        header_type,
        multifunction,
        bar0,
    })
}

/// Identifies and inspects the expected VIA Labs VL805 USB 3.0 controller.
pub fn probe_vl805(
    config: &PciConfig,
) -> Result<PciDeviceInfo, EnumerationError> {
    let device = inspect_endpoint(config, Bdf::VL805)?;

    if device.vendor_id != VL805_VENDOR_ID
        || device.device_id != VL805_DEVICE_ID
    {
        return Err(EnumerationError::UnexpectedDevice {
            vendor_id: device.vendor_id,
            device_id: device.device_id,
        });
    }

    Ok(device)
}