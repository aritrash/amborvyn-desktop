/*
 * Filename: exception.rs
 * Purpose: Installs AArch64 exception vectors, preserves exception context and handles fatal processor exceptions.
 */

use core::arch::{asm, global_asm};

global_asm!(include_str!("exception.S"));

unsafe extern "C" {
    static exception_vectors: u8;
}

const ESR_EC_SHIFT: u64 = 26;
const ESR_EC_MASK: u64 = 0x3F;
const ESR_EC_SVC64: u64 = 0x15;
const SVC_TEST_IMMEDIATE: u64 = 0x42;

#[repr(C, align(16))]
pub struct ExceptionFrame {
    pub registers: [u64; 31],
    pub original_sp: u64,
    pub esr: u64,
    pub elr: u64,
    pub far: u64,
    pub spsr: u64,
}

const _: () = assert!(core::mem::size_of::<ExceptionFrame>() == 288);

pub fn initialize() -> bool {
    let vectors = core::ptr::addr_of!(exception_vectors) as u64;
    if vectors == 0 || vectors & 0x7FF != 0 { return false; }
    unsafe {
        asm!("msr vbar_el1, {}", in(reg) vectors, options(nostack, preserves_flags));
        asm!("isb", options(nostack, preserves_flags));
    }
    let installed: u64;
    unsafe { asm!("mrs {}, vbar_el1", out(reg) installed, options(nostack, preserves_flags)); }
    installed == vectors
}

/// Triggers a synchronous exception from EL1. Only use during the dedicated test.
pub fn trigger_svc_test() -> ! {
    unsafe { asm!("svc #0x42", options(noreturn)); }
}

#[unsafe(no_mangle)]
pub extern "C" fn rust_exception_handler(esr: u64, elr: u64, far: u64, spsr: u64, frame: *const ExceptionFrame) -> ! {
    let exception_class = (esr >> ESR_EC_SHIFT) & ESR_EC_MASK;
    let immediate = esr & 0xFFFF;
    let expected = exception_class == ESR_EC_SVC64 && immediate == SVC_TEST_IMMEDIATE;

    // The frame resides on the dedicated per-CPU exception stack.
    let _ = (expected, frame);
    let frame_valid = !frame.is_null() && (frame as usize) & 0xF == 0;

    let exception_stack_top = unsafe {
        core::ptr::read_volatile(core::ptr::addr_of!((*crate::arch::aarch64::percpu::current()).exception_stack_top))
    };

    let frame_address = frame as usize;
    let frame_end = frame_address + core::mem::size_of::<ExceptionFrame>();

    let stack_valid = frame_valid && frame_address >= (exception_stack_top as usize).saturating_sub(288) && frame_end <= exception_stack_top as usize;

    crate::graphics::panic::render_exception(esr, elr, far, spsr);

    loop {
        unsafe { asm!("wfe", options(nomem, nostack, preserves_flags)); }
    }
}