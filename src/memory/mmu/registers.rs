/*
 * Filename: registers.rs
 * Purpose: Configures AArch64 EL1 translation registers and enables the MMU.
 */

use crate::memory::mmu::attributes::MAIR_VALUE;

const PAGE_SIZE: u64 = 4096;
const PAGE_MASK: u64 = PAGE_SIZE - 1;

const TCR_T0SZ: u64 = 25;
const TCR_IRGN0_WBWA: u64 = 0b01 << 8;
const TCR_ORGN0_WBWA: u64 = 0b01 << 10;
const TCR_SH0_INNER: u64 = 0b11 << 12;
const TCR_EPD1: u64 = 1 << 23;

const TCR_T0SZ_MASK: u64 = 0b11_1111;
const TCR_IRGN0_MASK: u64 = 0b11 << 8;
const TCR_ORGN0_MASK: u64 = 0b11 << 10;
const TCR_SH0_MASK: u64 = 0b11 << 12;
const TCR_EPD1_MASK: u64 = 1 << 23;
const TCR_IPS_MASK: u64 = 0b111 << 32;

const SCTLR_M: u64 = 1;

const ID_AA64MMFR0_PARANGE_MASK: u64 = 0xF;
const ID_AA64MMFR0_TGRAN4_SHIFT: u64 = 28;
const ID_AA64MMFR0_TGRAN4_MASK: u64 = 0xF << ID_AA64MMFR0_TGRAN4_SHIFT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterError {
    UnsupportedPhysicalAddressRange(u8),
    UnsupportedTranslationGranule,
    InvalidRootTableAddress,
    PhysicalAddressOutOfRange,
    RegisterConfigurationMismatch,
    TranslationAlreadyEnabled,
}

#[inline]
pub fn read_id_aa64mmfr0() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, ID_AA64MMFR0_EL1", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

#[inline]
pub fn read_mair_el1() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, MAIR_EL1", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

#[inline]
pub fn read_tcr_el1() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, TCR_EL1", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

#[inline]
pub fn read_ttbr0_el1() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, TTBR0_EL1", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

#[inline]
pub fn read_sctlr_el1() -> u64 {
    let value: u64;
    unsafe {
        core::arch::asm!("mrs {}, SCTLR_EL1", out(reg) value, options(nomem, nostack, preserves_flags));
    }
    value
}

/// Performs an actual EL1 stage-1 read translation using the hardware MMU.
pub fn hardware_translate(virtual_address: u64) -> Option<u64> {
    let par: u64;

    unsafe {
        core::arch::asm!(
            "at s1e1r, {address}",
            "isb",
            "mrs {result}, PAR_EL1",
            address = in(reg) virtual_address,
            result = out(reg) par,
            options(nostack, preserves_flags)
        );
    }

    // PAR_EL1 bit 0 indicates a translation fault.
    if par & 1 != 0 {
        return None;
    }

    const PAR_OUTPUT_ADDRESS_MASK: u64 = 0x0000_0FFF_FFFF_F000;
    Some((par & PAR_OUTPUT_ADDRESS_MASK) | (virtual_address & PAGE_MASK))
}

pub fn physical_address_bits() -> Result<u8, RegisterError> {
    let features = read_id_aa64mmfr0();
    let range = (features & ID_AA64MMFR0_PARANGE_MASK) as u8;

    let bits = match range {
        0 => 32,
        1 => 36,
        2 => 40,
        3 => 42,
        4 => 44,
        5 => 48,
        value => return Err(RegisterError::UnsupportedPhysicalAddressRange(value)),
    };

    Ok(bits)
}

pub fn physical_address_limit() -> Result<u64, RegisterError> {
    let bits = physical_address_bits()?;
    Ok(1u64 << bits)
}

fn validate_translation_granule() -> Result<(), RegisterError> {
    let features = read_id_aa64mmfr0();
    let granule = (features & ID_AA64MMFR0_TGRAN4_MASK) >> ID_AA64MMFR0_TGRAN4_SHIFT;

    if granule != 0 {
        return Err(RegisterError::UnsupportedTranslationGranule);
    }

    Ok(())
}

pub fn configure(root_table: u64) -> Result<(), RegisterError> {
    if root_table == 0 || root_table & PAGE_MASK != 0 {
        return Err(RegisterError::InvalidRootTableAddress);
    }

    validate_translation_granule()?;

    let physical_limit = physical_address_limit()?;

    if root_table >= physical_limit {
        return Err(RegisterError::PhysicalAddressOutOfRange);
    }

    let features = read_id_aa64mmfr0();
    let ips = features & ID_AA64MMFR0_PARANGE_MASK;

    let tcr_value =
        TCR_T0SZ
        | TCR_IRGN0_WBWA
        | TCR_ORGN0_WBWA
        | TCR_SH0_INNER
        | TCR_EPD1
        | (ips << 32);

    unsafe {
        core::arch::asm!(
            "msr MAIR_EL1, {mair}",
            "msr TCR_EL1, {tcr}",
            "msr TTBR0_EL1, {ttbr}",
            "dsb sy",
            "isb",
            mair = in(reg) MAIR_VALUE,
            tcr = in(reg) tcr_value,
            ttbr = in(reg) root_table,
            options(nostack, preserves_flags)
        );
    }

    let actual_mair = read_mair_el1();
    let actual_tcr = read_tcr_el1();
    let actual_ttbr = read_ttbr0_el1();

    let tcr_mask =
        TCR_T0SZ_MASK
        | TCR_IRGN0_MASK
        | TCR_ORGN0_MASK
        | TCR_SH0_MASK
        | TCR_EPD1_MASK
        | TCR_IPS_MASK;

    if actual_mair != MAIR_VALUE
        || actual_tcr & tcr_mask != tcr_value & tcr_mask
        || actual_ttbr & !0xFFFF_0000_0000_0FFF != root_table
    {
        return Err(RegisterError::RegisterConfigurationMismatch);
    }

    Ok(())
}

/// Verifies that EL1 translation registers are configured and translation remains disabled.
pub fn activation_ready(root_table: u64) -> bool {
    if root_table == 0 || root_table & PAGE_MASK != 0 { return false; }
    let physical_limit = match physical_address_limit() { Ok(limit) => limit, Err(_) => return false };
    if root_table >= physical_limit { return false; }
    if validate_translation_granule().is_err() { return false; }

    let features = read_id_aa64mmfr0();
    let expected_tcr = TCR_T0SZ | TCR_IRGN0_WBWA | TCR_ORGN0_WBWA | TCR_SH0_INNER | TCR_EPD1 | ((features & ID_AA64MMFR0_PARANGE_MASK) << 32);
    let tcr_mask = TCR_T0SZ_MASK | TCR_IRGN0_MASK | TCR_ORGN0_MASK | TCR_SH0_MASK | TCR_EPD1_MASK | TCR_IPS_MASK;
    let ttbr_mask = 0x0000_FFFF_FFFF_F000;

    read_mair_el1() == MAIR_VALUE
        && read_tcr_el1() & tcr_mask == expected_tcr & tcr_mask
        && read_ttbr0_el1() & ttbr_mask == root_table
        && read_sctlr_el1() & SCTLR_M == 0
}

pub fn enable_translation() -> Result<(), RegisterError> {
    let mut sctlr = read_sctlr_el1();

    if sctlr & SCTLR_M != 0 {
        return Err(RegisterError::TranslationAlreadyEnabled);
    }

    sctlr |= SCTLR_M;

    unsafe {
        core::arch::asm!(
            "dsb sy",
            "msr SCTLR_EL1, {value}",
            "isb",
            value = in(reg) sctlr,
            options(nostack, preserves_flags)
        );
    }

    if read_sctlr_el1() & SCTLR_M == 0 {
        return Err(RegisterError::RegisterConfigurationMismatch);
    }

    Ok(())
}

pub fn configure_legacy(root_table: u64) -> bool {
    configure(root_table).is_ok()
}

pub fn enable_translation_legacy() -> bool {
    enable_translation().is_ok()
}