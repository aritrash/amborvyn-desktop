/*
 * Filename: attributes.rs
 * Purpose: Defines MAIR memory attribute indices and encodings for AArch64 stage-1 translation.
 */

pub const ATTR_NORMAL_WB: u64 = 0;
pub const ATTR_DEVICE_NGNRNE: u64 = 1;
pub const ATTR_NORMAL_NC: u64 = 2;

pub const MAIR_NORMAL_WB: u64 = 0xFF;
pub const MAIR_DEVICE_NGNRNE: u64 = 0x00;
pub const MAIR_NORMAL_NC: u64 = 0x44;

pub const MAIR_VALUE: u64 =
    (MAIR_NORMAL_WB << (ATTR_NORMAL_WB * 8))
    | (MAIR_DEVICE_NGNRNE << (ATTR_DEVICE_NGNRNE * 8))
    | (MAIR_NORMAL_NC << (ATTR_NORMAL_NC * 8));