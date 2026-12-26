/*
 * Filename: pcie_host.rs
 * Purpose: Provides BCM2711 PCIe root-complex attachment, Linux-ordered
 *          bridge reset, SerDes initialization, inbound and outbound
 *          address-window configuration and PCIe link validation.
 */

use super::mmio::{MmioError, MmioRegion};
use super::pcie::PcieDmaTopology;

pub const PCIE_REGISTER_WINDOW_SIZE: usize = 0x1_0000;

pub mod registers {
    pub const RGR1_SW_INIT_1: usize = 0x9210;
    pub const HARD_DEBUG: usize = 0x4204;
    pub const MISC_CTRL: usize = 0x4008;
    pub const MISC_PCIE_STATUS: usize = 0x4068;
    pub const MISC_REVISION: usize = 0x406C;

    pub const RC_BAR1_CONFIG_LO: usize = 0x402C;
    pub const RC_BAR2_CONFIG_LO: usize = 0x4034;
    pub const RC_BAR3_CONFIG_LO: usize = 0x403C;

    pub const PCIE_OUTBOUND_WIN0_LO: usize = 0x400C;
    pub const PCIE_OUTBOUND_WIN0_HI: usize = 0x4010;

    pub const PCIE_OUTBOUND_WIN0_BASE_LIMIT: usize = 0x4070;
    pub const PCIE_OUTBOUND_WIN0_BASE_HI: usize = 0x4080;
    pub const PCIE_OUTBOUND_WIN0_LIMIT_HI: usize = 0x4084;

    pub const OUTBOUND_WINDOW_REGISTER_STRIDE: usize = 8;
    pub const OUTBOUND_BASE_LIMIT_REGISTER_STRIDE: usize = 4;

    pub const OUTBOUND_CPU_BASE_MASK: u32 = 0x0000_FFF0;
    pub const OUTBOUND_CPU_LIMIT_MASK: u32 = 0xFFF0_0000;
    pub const OUTBOUND_CPU_HIGH_MASK: u32 = 0x0000_00FF;

    pub const RGR1_PERST: u32 = 1 << 0;
    pub const RGR1_INIT: u32 = 1 << 1;

    pub const HARD_DEBUG_SERDES_IDDQ: u32 = 1 << 27;

    pub const STATUS_ROOT_COMPLEX: u32 = 1 << 7;
    pub const STATUS_LINK_IN_L23: u32 = 1 << 6;
    pub const STATUS_DATA_LINK_ACTIVE: u32 = 1 << 5;
    pub const STATUS_PHY_LINK_UP: u32 = 1 << 4;

    pub const MISC_CTRL_RCB_64B_MODE: u32 = 1 << 7;
    pub const MISC_CTRL_RCB_MPS_MODE: u32 = 1 << 10;
    pub const MISC_CTRL_SCB_ACCESS_EN: u32 = 1 << 12;
    pub const MISC_CTRL_CFG_READ_UR_MODE: u32 = 1 << 13;
    pub const MISC_CTRL_MAX_BURST_SIZE_MASK: u32 = 0b11 << 20;

    pub const MISC_CTRL_SCB0_SIZE_MASK: u32 = 0xF800_0000;
    pub const MISC_CTRL_SCB1_SIZE_MASK: u32 = 0x07C0_0000;
    pub const MISC_CTRL_SCB2_SIZE_MASK: u32 = 0x0000_001F;

    pub const MISC_CTRL_SCB_SIZE_MASK: u32 =
        MISC_CTRL_SCB0_SIZE_MASK
        | MISC_CTRL_SCB1_SIZE_MASK
        | MISC_CTRL_SCB2_SIZE_MASK;
}

const RESET_DELAY_US: u64 = 150;
const SERDES_DELAY_US: u64 = 150;
const MIN_SCB_SIZE: u64 = 1 << 15;
const MAX_INBOUND_BAR_LOG2: u32 = 36;
const MAX_SCB_SIZE_ENCODING: u32 = 31;

const MAX_OUTBOUND_WINDOWS: usize = 3;
const OUTBOUND_ADDRESS_GRANULARITY: u64 = 1 << 20;
const MAX_OUTBOUND_CPU_MB: u64 = 0x000F_FFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcieHostError {
    Mmio(MmioError),
    NotRootComplex,
    LinkTimeout,
    TimerUnavailable,
    InvalidDmaTopology,
    InvalidScbSize,
    InvalidScbEncoding,
    InboundWindowMisaligned,
    UnsupportedInboundWindowSize,
    PcieOffsetInRestrictedRange,
    EndpointNotInReset,
    InvalidOutboundTopology,
    TooManyOutboundWindows,
    OutboundWindowMisaligned,
    UnsupportedOutboundWindow,
    OutboundWindowOverlap,
    OutboundWindowReadbackFailed,
}

impl From<MmioError> for PcieHostError {
    fn from(error: MmioError) -> Self {
        Self::Mmio(error)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkStatus {
    pub raw: u32,
    pub root_complex: bool,
    pub phy_link_up: bool,
    pub data_link_active: bool,
    pub link_in_l23: bool,
}

impl LinkStatus {
    #[inline]
    pub const fn is_up(&self) -> bool {
        self.root_complex && self.phy_link_up && self.data_link_active
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcieHostInfo {
    pub revision: u32,
    pub link: LinkStatus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcieResetState {
    pub raw: u32,
    pub init_asserted: bool,
    pub perst_asserted: bool,
}

/// Calculated inbound BAR2 configuration.
///
/// The BCM2711 inbound memory window maps PCIe DMA addresses to CPU
/// physical memory beginning at physical address zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InboundWindowInfo {
    pub pci_offset: u64,
    pub cpu_base: u64,
    pub size: u64,
    pub bar_size_encoding: u32,
    pub scb_total_size: u64,
    pub scb_count: usize,
    pub scb_sizes_inferred: bool,
}

/// One validated BCM2711 outbound translation window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutboundWindowInfo {
    pub window_index: usize,
    pub pci_base: u64,
    pub cpu_base: u64,
    pub cpu_limit: u64,
    pub size: u64,
}

/// Fixed-capacity collection of validated outbound windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutboundWindowSet {
    windows: [OutboundWindowInfo; MAX_OUTBOUND_WINDOWS],
    count: usize,
}

impl OutboundWindowSet {
    const EMPTY_WINDOW: OutboundWindowInfo = OutboundWindowInfo {
        window_index: 0,
        pci_base: 0,
        cpu_base: 0,
        cpu_limit: 0,
        size: 0,
    };

    const fn empty() -> Self {
        Self {
            windows: [Self::EMPTY_WINDOW; MAX_OUTBOUND_WINDOWS],
            count: 0,
        }
    }

    #[inline]
    pub fn windows(&self) -> &[OutboundWindowInfo] {
        &self.windows[..self.count]
    }

    #[inline]
    pub const fn count(&self) -> usize {
        self.count
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.count == 0
    }
}

pub struct PcieHost {
    registers: MmioRegion,
}

impl PcieHost {
    /*
     * Attaches to an already mapped BCM2711 PCIe register region.
     *
     * # Safety
     * The supplied address must be the CPU physical register base obtained
     * from the validated BCM2711 FDT node. The peripheral aperture must
     * already be mapped with Device-nGnRnE attributes.
     */
    pub unsafe fn new(register_base: u64) -> Result<Self, PcieHostError> {
        let registers = unsafe {
            MmioRegion::new(register_base, PCIE_REGISTER_WINDOW_SIZE)?
        };

        Ok(Self { registers })
    }

    #[inline]
    pub fn read_register(&self, offset: usize) -> Result<u32, PcieHostError> {
        Ok(self.registers.read32(offset)?)
    }

    #[inline]
    fn write_register(&self, offset: usize, value: u32) -> Result<(), PcieHostError> {
        self.registers.write32(offset, value)?;
        Ok(())
    }

    #[inline]
    fn set_register_bits(&self, offset: usize, bits: u32) -> Result<(), PcieHostError> {
        let value = self.registers.read32(offset)?;
        self.registers.write32(offset, value | bits)?;
        Ok(())
    }

    #[inline]
    fn clear_register_bits(&self, offset: usize, bits: u32) -> Result<(), PcieHostError> {
        let value = self.registers.read32(offset)?;
        self.registers.write32(offset, value & !bits)?;
        Ok(())
    }

    /*
     * Reads the architectural generic timer frequency and counter.
     * These registers are readable from AArch64 EL1.
     */
    #[inline]
    fn timer_frequency() -> u64 {
        let frequency: u64;

        unsafe {
            core::arch::asm!(
                "mrs {}, cntfrq_el0",
                out(reg) frequency,
                options(nomem, nostack, preserves_flags)
            );
        }

        frequency
    }

    #[inline]
    fn timer_counter() -> u64 {
        let counter: u64;

        unsafe {
            core::arch::asm!(
                "mrs {}, cntpct_el0",
                out(reg) counter,
                options(nomem, nostack, preserves_flags)
            );
        }

        counter
    }

    /*
     * Configures BCM2711 PCIe miscellaneous control fields.
     *
     * Values follow the BCM2711 branch of Linux brcm_pcie_setup().
     * SCB size fields are configured separately after calculating
     * the actual inbound memory-controller layout.
     */
    pub fn configure_misc_control(&self) -> Result<u32, PcieHostError> {
        let mask =
            registers::MISC_CTRL_SCB_ACCESS_EN
            | registers::MISC_CTRL_CFG_READ_UR_MODE
            | registers::MISC_CTRL_MAX_BURST_SIZE_MASK
            | registers::MISC_CTRL_RCB_MPS_MODE
            | registers::MISC_CTRL_RCB_64B_MODE;

        let value = self.registers.read32(registers::MISC_CTRL)?;

        let configured =
            (value & !mask)
            | registers::MISC_CTRL_SCB_ACCESS_EN
            | registers::MISC_CTRL_CFG_READ_UR_MODE
            | registers::MISC_CTRL_RCB_MPS_MODE
            | registers::MISC_CTRL_RCB_64B_MODE;

        self.registers.write32(registers::MISC_CTRL, configured)?;

        Ok(configured)
    }

    /*
     * Delays using the architectural physical counter.
     * This avoids depending on compiler-loop timing or CPU frequency.
     */
    fn delay_us(duration_us: u64) -> Result<(), PcieHostError> {
        let frequency = Self::timer_frequency();

        if frequency == 0 {
            return Err(PcieHostError::TimerUnavailable);
        }

        let required_ticks =
            ((frequency as u128) * (duration_us as u128) + 999_999) / 1_000_000;

        let start = Self::timer_counter();

        while (Self::timer_counter().wrapping_sub(start) as u128) < required_ticks {
            core::hint::spin_loop();
        }

        Ok(())
    }

    /*
     * Captures the current bridge reset state.
     * This is safe to call before or after initialization.
     */
    pub fn reset_state(&self) -> Result<PcieResetState, PcieHostError> {
        let raw = self.registers.read32(registers::RGR1_SW_INIT_1)?;

        Ok(PcieResetState {
            raw,
            init_asserted: raw & registers::RGR1_INIT != 0,
            perst_asserted: raw & registers::RGR1_PERST != 0,
        })
    }

    /*
     * Performs the BCM2711 bridge reset and SerDes release sequence
     * used by Linux brcm_pcie_setup().
     *
     * Sequence:
     * 1. Assert bridge software INIT.
     * 2. Assert endpoint PERST.
     * 3. Wait 100-200 microseconds.
     * 4. Deassert bridge software INIT.
     * 5. Clear SerDes IDDQ.
     * 6. Wait 100-200 microseconds for SerDes stabilization.
     *
     * The endpoint remains in PERST after this method returns.
     */
    pub fn initialize_bridge_reset_and_serdes(&self) -> Result<(), PcieHostError> {
        self.set_register_bits(
            registers::RGR1_SW_INIT_1,
            registers::RGR1_INIT,
        )?;

        self.set_register_bits(
            registers::RGR1_SW_INIT_1,
            registers::RGR1_PERST,
        )?;

        Self::delay_us(RESET_DELAY_US)?;

        self.clear_register_bits(
            registers::RGR1_SW_INIT_1,
            registers::RGR1_INIT,
        )?;

        self.clear_register_bits(
            registers::HARD_DEBUG,
            registers::HARD_DEBUG_SERDES_IDDQ,
        )?;

        Self::delay_us(SERDES_DELAY_US)?;

        Ok(())
    }

    /*
     * Encodes an inbound BAR size using the BCM2711 hardware format.
     *
     * Supported encoding:
     * 32 KiB: special encoding.
     * 64 KiB through 64 GiB: log2(size) - 15.
     */
    fn encode_inbound_bar_size(size: u64) -> Result<u32, PcieHostError> {
        if size < MIN_SCB_SIZE || !size.is_power_of_two() {
            return Err(PcieHostError::UnsupportedInboundWindowSize);
        }

        let log2 = size.trailing_zeros();

        let encoding = match log2 {
            15 => 0x1F,
            16..=MAX_INBOUND_BAR_LOG2 => log2 - 15,
            _ => return Err(PcieHostError::UnsupportedInboundWindowSize),
        };

        Ok(encoding)
    }

    /*
     * Encodes one memory-controller size for the MISC_CTRL SCB fields.
     *
     * Linux uses ilog2(memc_size) - 15.
     * Each SCB size field is five bits wide.
     */
    fn encode_scb_size(size: u64) -> Result<u32, PcieHostError> {
        if size < MIN_SCB_SIZE || !size.is_power_of_two() {
            return Err(PcieHostError::InvalidScbSize);
        }

        let encoding = size.trailing_zeros()
            .checked_sub(15)
            .ok_or(PcieHostError::InvalidScbEncoding)?;

        if encoding > MAX_SCB_SIZE_ENCODING {
            return Err(PcieHostError::InvalidScbEncoding);
        }

        Ok(encoding)
    }

    /*
     * Calculates the BCM2711 inbound BAR2 configuration.
     *
     * BAR2 maps the aggregate SCB memory-controller aperture.
     * Its PCIe offset is the lowest PCIe address in dma-ranges.
     * Its CPU-side base is fixed at zero by the BCM2711 implementation.
     *
     * No hardware registers are modified by this method.
     */
    pub fn calculate_inbound_window(
        topology: &PcieDmaTopology,
    ) -> Result<InboundWindowInfo, PcieHostError> {
        let ranges = topology.dma_ranges();
        let scb_sizes = topology.scb_sizes();

        if ranges.is_empty() || scb_sizes.is_empty() {
            return Err(PcieHostError::InvalidDmaTopology);
        }

        let mut lowest_pci_address = u64::MAX;

        for range in ranges {
            if !range.is_valid() {
                return Err(PcieHostError::InvalidDmaTopology);
            }

            lowest_pci_address = lowest_pci_address.min(range.pci_base);
        }

        if lowest_pci_address == u64::MAX {
            return Err(PcieHostError::InvalidDmaTopology);
        }

        let scb_total_size = topology
            .total_scb_size()
            .ok_or(PcieHostError::InvalidScbSize)?;

        if scb_total_size == 0 {
            return Err(PcieHostError::InvalidScbSize);
        }

        for size in scb_sizes {
            Self::encode_scb_size(*size)?;
        }

        let bar_size = scb_total_size
            .checked_next_power_of_two()
            .ok_or(PcieHostError::UnsupportedInboundWindowSize)?;

        let bar_size_encoding = Self::encode_inbound_bar_size(bar_size)?;

        if lowest_pci_address & (bar_size - 1) != 0 {
            return Err(PcieHostError::InboundWindowMisaligned);
        }

        /*
         * BCM2711 early Pi 4 revisions have an inbound addressing
         * restriction: PCIe offsets must not fall in the interval
         * (2 GiB, 4 GiB).
         */
        if lowest_pci_address < 0x1_0000_0000
            && lowest_pci_address > 0x8000_0000
        {
            return Err(PcieHostError::PcieOffsetInRestrictedRange);
        }

        lowest_pci_address
            .checked_add(bar_size)
            .ok_or(PcieHostError::InvalidDmaTopology)?;

        Ok(InboundWindowInfo {
            pci_offset: lowest_pci_address,
            cpu_base: 0,
            size: bar_size,
            bar_size_encoding,
            scb_total_size,
            scb_count: scb_sizes.len(),
            scb_sizes_inferred: topology.scb_sizes_inferred(),
        })
    }

    /*
     * Programs the three BCM2711 root-complex inbound BARs.
     *
     * BAR1: disabled.
     * BAR2: main system-memory inbound aperture.
     * BAR3: disabled.
     *
     * BAR2 is enabled last, after its SCB size fields and upper
     * address have been configured.
     */
    pub fn configure_inbound_windows(
        &self,
        topology: &PcieDmaTopology,
    ) -> Result<InboundWindowInfo, PcieHostError> {
        let reset = self.reset_state()?;

        if !reset.perst_asserted {
            return Err(PcieHostError::EndpointNotInReset);
        }

        let info = Self::calculate_inbound_window(topology)?;

        /*
         * Disable BAR2 first, preventing a partially updated window
         * from becoming active during configuration.
         */
        self.write_register(registers::RC_BAR2_CONFIG_LO, 0)?;
        self.write_register(registers::RC_BAR2_CONFIG_LO + 4, 0)?;

        /*
         * BAR1 and BAR3 are not used by the BCM2711 main-memory
         * inbound mapping.
         */
        self.write_register(registers::RC_BAR1_CONFIG_LO, 0)?;
        self.write_register(registers::RC_BAR1_CONFIG_LO + 4, 0)?;
        self.write_register(registers::RC_BAR3_CONFIG_LO, 0)?;
        self.write_register(registers::RC_BAR3_CONFIG_LO + 4, 0)?;

        /*
         * Construct the SCB size fields.
         * The unused controller fields remain zero.
         */
        let scb_masks = [
            registers::MISC_CTRL_SCB0_SIZE_MASK,
            registers::MISC_CTRL_SCB1_SIZE_MASK,
            registers::MISC_CTRL_SCB2_SIZE_MASK,
        ];

        let scb_shifts = [27u32, 22u32, 0u32];
        let mut scb_value = 0u32;

        for (index, size) in topology.scb_sizes().iter().enumerate() {
            if index >= scb_masks.len() {
                return Err(PcieHostError::InvalidScbSize);
            }

            let encoding = Self::encode_scb_size(*size)?;
            scb_value |= (encoding << scb_shifts[index]) & scb_masks[index];
        }

        let misc_control = self.registers.read32(registers::MISC_CTRL)?;

        let configured_misc =
            (misc_control & !registers::MISC_CTRL_SCB_SIZE_MASK)
            | scb_value;

        self.registers.write32(
            registers::MISC_CTRL,
            configured_misc,
        )?;

        /*
         * Program BAR2's upper PCIe address before enabling its
         * lower configuration dword.
         */
        self.write_register(
            registers::RC_BAR2_CONFIG_LO + 4,
            (info.pci_offset >> 32) as u32,
        )?;

        let bar2_low =
            (info.pci_offset as u32 & !0x1F)
            | (info.bar_size_encoding & 0x1F);

        /*
         * BAR2 becomes active with this final write.
         */
        self.write_register(
            registers::RC_BAR2_CONFIG_LO,
            bar2_low,
        )?;

        Ok(info)
    }

    /*
     * Calculates and validates the outbound translation windows.
     *
     * BCM2711 outbound CPU apertures are described in 1 MiB units.
     * The CPU base and inclusive limit are encoded using:
     *
     *   low 12 MB-address bits: BASE_LIMIT register
     *   upper 8 MB-address bits: BASE_HI / LIMIT_HI registers
     *
     * PCIe destination addresses are programmed as full 64-bit
     * addresses and do not have the same 1 MiB alignment restriction.
     *
     * This method performs no MMIO.
     */
    pub fn calculate_outbound_windows(
        topology: &PcieDmaTopology,
    ) -> Result<OutboundWindowSet, PcieHostError> {
        let ranges = topology.outbound_ranges();

        if ranges.is_empty() {
            return Err(PcieHostError::InvalidOutboundTopology);
        }

        if ranges.len() > MAX_OUTBOUND_WINDOWS {
            return Err(PcieHostError::TooManyOutboundWindows);
        }

        let mut result = OutboundWindowSet::empty();

        for (index, range) in ranges.iter().enumerate() {
            if !range.is_valid() {
                return Err(PcieHostError::InvalidOutboundTopology);
            }

            if range.cpu_base % OUTBOUND_ADDRESS_GRANULARITY != 0
                || range.size % OUTBOUND_ADDRESS_GRANULARITY != 0
            {
                return Err(PcieHostError::OutboundWindowMisaligned);
            }

            let cpu_end_exclusive = range.cpu_base
                .checked_add(range.size)
                .ok_or(PcieHostError::UnsupportedOutboundWindow)?;

            let pci_end_exclusive = range.pci_base
                .checked_add(range.size)
                .ok_or(PcieHostError::UnsupportedOutboundWindow)?;

            if cpu_end_exclusive == 0 || pci_end_exclusive == 0 {
                return Err(PcieHostError::UnsupportedOutboundWindow);
            }

            let cpu_limit = cpu_end_exclusive - 1;
            let cpu_base_mb = range.cpu_base / OUTBOUND_ADDRESS_GRANULARITY;
            let cpu_limit_mb = cpu_limit / OUTBOUND_ADDRESS_GRANULARITY;

            if cpu_base_mb > MAX_OUTBOUND_CPU_MB
                || cpu_limit_mb > MAX_OUTBOUND_CPU_MB
            {
                return Err(PcieHostError::UnsupportedOutboundWindow);
            }

            /*
             * Reject overlapping CPU apertures or PCIe destination
             * apertures. Overlap would make translation ambiguous.
             */
            for existing in result.windows() {
                let existing_cpu_end = existing.cpu_base
                    .checked_add(existing.size)
                    .ok_or(PcieHostError::InvalidOutboundTopology)?;

                let existing_pci_end = existing.pci_base
                    .checked_add(existing.size)
                    .ok_or(PcieHostError::InvalidOutboundTopology)?;

                let cpu_overlap =
                    range.cpu_base < existing_cpu_end
                    && existing.cpu_base < cpu_end_exclusive;

                let pci_overlap =
                    range.pci_base < existing_pci_end
                    && existing.pci_base < pci_end_exclusive;

                if cpu_overlap || pci_overlap {
                    return Err(PcieHostError::OutboundWindowOverlap);
                }
            }

            result.windows[index] = OutboundWindowInfo {
                window_index: index,
                pci_base: range.pci_base,
                cpu_base: range.cpu_base,
                cpu_limit,
                size: range.size,
            };

            result.count += 1;
        }

        Ok(result)
    }

    /*
     * Programs one validated outbound translation window.
     *
     * PCIe destination:
     *   0x400C + 8 * window: PCIe base low
     *   0x4010 + 8 * window: PCIe base high
     *
     * CPU aperture:
     *   0x4070 + 4 * window: CPU base/limit low fields
     *   0x4080 + 8 * window: CPU base high field
     *   0x4084 + 8 * window: CPU limit high field
     *
     * Unrelated CPU aperture register bits are preserved.
     */
    fn program_outbound_window(
        &self,
        info: &OutboundWindowInfo,
    ) -> Result<(), PcieHostError> {
        let index = info.window_index;

        let pci_low_register =
            registers::PCIE_OUTBOUND_WIN0_LO
            + index * registers::OUTBOUND_WINDOW_REGISTER_STRIDE;

        let pci_high_register =
            registers::PCIE_OUTBOUND_WIN0_HI
            + index * registers::OUTBOUND_WINDOW_REGISTER_STRIDE;

        let base_limit_register =
            registers::PCIE_OUTBOUND_WIN0_BASE_LIMIT
            + index * registers::OUTBOUND_BASE_LIMIT_REGISTER_STRIDE;

        let base_high_register =
            registers::PCIE_OUTBOUND_WIN0_BASE_HI
            + index * registers::OUTBOUND_WINDOW_REGISTER_STRIDE;

        let limit_high_register =
            registers::PCIE_OUTBOUND_WIN0_LIMIT_HI
            + index * registers::OUTBOUND_WINDOW_REGISTER_STRIDE;

        let cpu_base_mb = info.cpu_base / OUTBOUND_ADDRESS_GRANULARITY;
        let cpu_limit_mb = info.cpu_limit / OUTBOUND_ADDRESS_GRANULARITY;

        let base_limit_value =
            (((cpu_base_mb as u32) & 0xFFF) << 4)
            | (((cpu_limit_mb as u32) & 0xFFF) << 20);

        let base_high_value = ((cpu_base_mb >> 12) as u32)
            & registers::OUTBOUND_CPU_HIGH_MASK;

        let limit_high_value = ((cpu_limit_mb >> 12) as u32)
            & registers::OUTBOUND_CPU_HIGH_MASK;

        /*
         * Program PCIe destination address.
         * These registers contain the complete 64-bit PCIe address.
         */
        self.write_register(pci_low_register, info.pci_base as u32)?;
        self.write_register(pci_high_register, (info.pci_base >> 32) as u32)?;

        /*
         * Program CPU base and inclusive limit, preserving unrelated
         * fields in the shared register.
         */
        let old_base_limit = self.registers.read32(base_limit_register)?;

        let new_base_limit =
            (old_base_limit
                & !(registers::OUTBOUND_CPU_BASE_MASK
                    | registers::OUTBOUND_CPU_LIMIT_MASK))
            | base_limit_value;

        self.write_register(base_limit_register, new_base_limit)?;

        /*
         * The high CPU address fields occupy the low eight bits.
         * Preserve all remaining bits.
         */
        let old_base_high = self.registers.read32(base_high_register)?;

        let new_base_high =
            (old_base_high & !registers::OUTBOUND_CPU_HIGH_MASK)
            | base_high_value;

        self.write_register(base_high_register, new_base_high)?;

        let old_limit_high = self.registers.read32(limit_high_register)?;

        let new_limit_high =
            (old_limit_high & !registers::OUTBOUND_CPU_HIGH_MASK)
            | limit_high_value;

        self.write_register(limit_high_register, new_limit_high)?;

        /*
         * Read back every programmed register.
         * This catches address truncation and unexpected register state.
         */
        let read_pci_low = self.registers.read32(pci_low_register)?;
        let read_pci_high = self.registers.read32(pci_high_register)?;
        let read_base_limit = self.registers.read32(base_limit_register)?;
        let read_base_high = self.registers.read32(base_high_register)?;
        let read_limit_high = self.registers.read32(limit_high_register)?;

        if read_pci_low != info.pci_base as u32
            || read_pci_high != (info.pci_base >> 32) as u32
            || (read_base_limit
                & (registers::OUTBOUND_CPU_BASE_MASK
                    | registers::OUTBOUND_CPU_LIMIT_MASK))
                != base_limit_value
            || (read_base_high & registers::OUTBOUND_CPU_HIGH_MASK)
                != base_high_value
            || (read_limit_high & registers::OUTBOUND_CPU_HIGH_MASK)
                != limit_high_value
        {
            return Err(PcieHostError::OutboundWindowReadbackFailed);
        }

        Ok(())
    }

    /*
     * Configures all outbound windows described by the validated FDT
     * PCIe ranges.
     *
     * All topology and address validation completes before the first
     * hardware register is modified.
     *
     * The endpoint must remain in PERST during configuration.
     * This method does not release PERST or initiate link training.
     */
    pub fn configure_outbound_windows(
        &self,
        topology: &PcieDmaTopology,
    ) -> Result<OutboundWindowSet, PcieHostError> {
        let reset = self.reset_state()?;

        if !reset.perst_asserted {
            return Err(PcieHostError::EndpointNotInReset);
        }

        let windows = Self::calculate_outbound_windows(topology)?;

        /*
         * All windows have been validated. Only now begin MMIO writes.
         */
        for info in windows.windows() {
            self.program_outbound_window(info)?;
        }

        Ok(windows)
    }

    /*
     * Releases endpoint PERST.
     *
     * Call only after MISC_CTRL, inbound windows and outbound
     * address translation windows have been configured successfully.
     */
    pub fn release_endpoint_reset(&self) -> Result<(), PcieHostError> {
        self.clear_register_bits(
            registers::RGR1_SW_INIT_1,
            registers::RGR1_PERST,
        )
    }

    #[inline]
    pub fn link_status(&self) -> Result<LinkStatus, PcieHostError> {
        let raw = self.registers.read32(registers::MISC_PCIE_STATUS)?;

        Ok(LinkStatus {
            raw,
            root_complex: raw & registers::STATUS_ROOT_COMPLEX != 0,
            phy_link_up: raw & registers::STATUS_PHY_LINK_UP != 0,
            data_link_active: raw & registers::STATUS_DATA_LINK_ACTIVE != 0,
            link_in_l23: raw & registers::STATUS_LINK_IN_L23 != 0,
        })
    }

    pub fn inspect(&self) -> Result<PcieHostInfo, PcieHostError> {
        let link = self.link_status()?;

        if !link.root_complex {
            return Err(PcieHostError::NotRootComplex);
        }

        let revision = self.registers.read32(registers::MISC_REVISION)?;

        Ok(PcieHostInfo {
            revision,
            link,
        })
    }

    /*
     * Waits for the PHY and data link to become active.
     * max_polls is an iteration bound, not a time duration.
     */
    pub fn wait_for_link(
        &self,
        max_polls: usize,
    ) -> Result<LinkStatus, PcieHostError> {
        for _ in 0..max_polls {
            let status = self.link_status()?;

            if !status.root_complex {
                return Err(PcieHostError::NotRootComplex);
            }

            if status.is_up() {
                return Ok(status);
            }

            core::hint::spin_loop();
        }

        Err(PcieHostError::LinkTimeout)
    }

    /*
     * Time-bounded link training.
     * timeout_us is an actual timer duration rather than a CPU-loop count.
     */
    pub fn wait_for_link_timeout(
        &self,
        timeout_us: u64,
    ) -> Result<LinkStatus, PcieHostError> {
        let frequency = Self::timer_frequency();

        if frequency == 0 {
            return Err(PcieHostError::TimerUnavailable);
        }

        let required_ticks =
            ((frequency as u128) * (timeout_us as u128) + 999_999) / 1_000_000;

        let start = Self::timer_counter();

        loop {
            let status = self.link_status()?;

            if !status.root_complex {
                return Err(PcieHostError::NotRootComplex);
            }

            if status.is_up() {
                return Ok(status);
            }

            if (Self::timer_counter().wrapping_sub(start) as u128) >= required_ticks {
                return Err(PcieHostError::LinkTimeout);
            }

            core::hint::spin_loop();
        }
    }

    pub fn wait_and_inspect(
        &self,
        max_polls: usize,
    ) -> Result<PcieHostInfo, PcieHostError> {
        self.wait_for_link(max_polls)?;
        self.inspect()
    }

    pub fn wait_and_inspect_timeout(
        &self,
        timeout_us: u64,
    ) -> Result<PcieHostInfo, PcieHostError> {
        self.wait_for_link_timeout(timeout_us)?;
        self.inspect()
    }
}