/*
 * Filename: mod.rs
 * Purpose: Exposes physical memory management and memory-map facilities.
 */

pub mod map;
pub mod reservations;
pub mod fdt;
pub mod layout;
pub mod buddy;
pub mod mmu;