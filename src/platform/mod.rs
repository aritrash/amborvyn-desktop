/*
 * Filename: mod.rs
 * Purpose: Exposes hardware platform implementations and common platform interfaces.
 */

pub mod bcm2711;

pub use bcm2711::{
    ARM_LOCAL_PERIPHERAL_BASE,
    ARM_LOCAL_PERIPHERAL_END,
    MAIN_PERIPHERAL_BASE,
    MAIN_PERIPHERAL_END,
    PERIPHERAL_BASE,
    PERIPHERAL_END,
    PERIPHERAL_L1_INDEX,
    PERIPHERAL_SIZE,
};