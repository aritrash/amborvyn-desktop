/*
 * Filename: timer.rs
 * Purpose: Provides access to the ARM Generic Physical Counter and timing operations.
 */

#[inline]
pub fn frequency() -> u64 {
    let frequency: u64;
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) frequency, options(nomem, nostack, preserves_flags)); }
    frequency
}

#[inline]
pub fn ticks() -> u64 {
    let counter: u64;
    unsafe { core::arch::asm!("mrs {}, cntpct_el0", out(reg) counter, options(nomem, nostack, preserves_flags)); }
    counter
}

pub fn uptime_ns() -> u64 {
    let frequency = frequency();
    if frequency == 0 { return 0; }
    let counter = ticks() as u128;
    ((counter * 1_000_000_000u128) / frequency as u128).min(u64::MAX as u128) as u64
}

pub fn delay_us(microseconds: u64) {
    let frequency = frequency();
    if frequency == 0 || microseconds == 0 { return; }
    let target = ((frequency as u128 * microseconds as u128) / 1_000_000).min(u64::MAX as u128) as u64;
    let start = ticks();
    while ticks().wrapping_sub(start) < target { core::hint::spin_loop(); }
}

pub fn delay_ms(milliseconds: u64) {
    let frequency = frequency();
    if frequency == 0 || milliseconds == 0 { return; }
    let target = ((frequency as u128 * milliseconds as u128) / 1_000).min(u64::MAX as u128) as u64;
    let start = ticks();
    while ticks().wrapping_sub(start) < target { core::hint::spin_loop(); }
}