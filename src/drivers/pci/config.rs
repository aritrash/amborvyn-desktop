/*
 * Filename: config.rs
 * Purpose: Implements BCM2711 PCIe configuration-space transactions for
 *          root-complex and downstream PCI devices.
 */

use crate::platform::bcm2711::mmio::{MmioError, MmioRegion};

pub const CONFIG_SPACE_SIZE: usize = 0x1000;

pub mod registers {
    pub const EXT_CFG_DATA: usize = 0x8000;
    pub const EXT_CFG_INDEX: usize = 0x9000;
    pub const PCIE_STATUS: usize = 0x4068;

    pub const STATUS_DATA_LINK_ACTIVE: u32 = 1 << 5;
    pub const STATUS_PHY_LINK_UP: u32 = 1 << 4;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    Mmio(MmioError),
    InvalidRegisterOffset,
    InvalidBus,
    InvalidDevice,
    InvalidFunction,
    LinkDown,
}

impl From<MmioError> for ConfigError {
    fn from(error: MmioError) -> Self {
        Self::Mmio(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bdf {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl Bdf {
    pub const ROOT_COMPLEX: Self = Self {
        bus: 0,
        device: 0,
        function: 0,
    };

    pub const VL805: Self = Self {
        bus: 1,
        device: 0,
        function: 0,
    };

    pub const fn new(bus: u8, device: u8, function: u8) -> Self {
        Self {
            bus,
            device,
            function,
        }
    }

    pub const fn selector(&self) -> u32 {
        ((self.bus as u32) << 20)
            | ((self.device as u32) << 15)
            | ((self.function as u32) << 12)
    }
}

pub struct PciConfig {
    registers: MmioRegion,
}

impl PciConfig {
    /// Creates a configuration-space accessor for the BCM2711 PCIe host.
    ///
    /// # Safety
    /// register_base must refer to the validated BCM2711 PCIe register
    /// window, already mapped using Device-nGnRnE memory attributes.
    /// The PCIe controller must remain initialized while this object exists.
    pub unsafe fn new(register_base: u64) -> Result<Self, ConfigError> {
        let registers = unsafe {
            MmioRegion::new(register_base, 0xA000)?
        };

        Ok(Self { registers })
    }

    fn validate_access(bdf: Bdf, offset: usize) -> Result<(), ConfigError> {
        if offset & 3 != 0 || offset >= CONFIG_SPACE_SIZE {
            return Err(ConfigError::InvalidRegisterOffset);
        }

        if bdf.device >= 32 {
            return Err(ConfigError::InvalidDevice);
        }

        if bdf.function >= 8 {
            return Err(ConfigError::InvalidFunction);
        }

        match bdf.bus {
            0 if bdf.device == 0 && bdf.function == 0 => Ok(()),
            0 => Err(ConfigError::InvalidDevice),
            1 if bdf.device == 0 => Ok(()),
            1 => Err(ConfigError::InvalidDevice),
            _ => Err(ConfigError::InvalidBus),
        }
    }

    #[inline]
    fn select_downstream(&self, bdf: Bdf) -> Result<(), ConfigError> {
        let status = self.registers.read32(registers::PCIE_STATUS)?;

        let required = registers::STATUS_DATA_LINK_ACTIVE
            | registers::STATUS_PHY_LINK_UP;

        if status & required != required {
            return Err(ConfigError::LinkDown);
        }

        self.registers.write32(
            registers::EXT_CFG_INDEX,
            bdf.selector(),
        )?;

        Ok(())
    }

    /// Reads an aligned 32-bit PCI configuration register.
    pub fn read32(&self, bdf: Bdf, offset: usize) -> Result<u32, ConfigError> {
        Self::validate_access(bdf, offset)?;

        if bdf.bus == 0 {
            return Ok(self.registers.read32(offset)?);
        }

        self.select_downstream(bdf)?;

        Ok(self.registers.read32(registers::EXT_CFG_DATA + offset)?)
    }

    /// Writes an aligned 32-bit PCI configuration register.
    pub fn write32(&self, bdf: Bdf, offset: usize, value: u32) -> Result<(), ConfigError> {
        Self::validate_access(bdf, offset)?;

        if bdf.bus == 0 {
            self.registers.write32(offset, value)?;
            return Ok(());
        }

        self.select_downstream(bdf)?;

        self.registers.write32(
            registers::EXT_CFG_DATA + offset,
            value,
        )?;

        Ok(())
    }

    /// Reads the combined vendor ID and device ID register.
    pub fn read_id(&self, bdf: Bdf) -> Result<(u16, u16), ConfigError> {
        let value = self.read32(bdf, 0x00)?;

        Ok((
            value as u16,
            (value >> 16) as u16,
        ))
    }

    /// Reads the PCI command and status register.
    pub fn read_command_status(&self, bdf: Bdf) -> Result<(u16, u16), ConfigError> {
        let value = self.read32(bdf, 0x04)?;

        Ok((
            value as u16,
            (value >> 16) as u16,
        ))
    }

    /// Reads the PCI class code and revision register.
    pub fn read_class_revision(&self, bdf: Bdf) -> Result<(u8, u8, u8, u8), ConfigError> {
        let value = self.read32(bdf, 0x08)?;

        Ok((
            value as u8,
            (value >> 8) as u8,
            (value >> 16) as u8,
            (value >> 24) as u8,
        ))
    }
}