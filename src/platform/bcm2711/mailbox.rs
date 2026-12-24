/*
 * Filename: mailbox.rs
 * Purpose: Implements the BCM2711 property mailbox and requests a 1280x720 framebuffer.
 */

use core::ptr::{addr_of_mut, read_volatile, write_volatile};

const MAILBOX_BASE: usize = 0xFE00_B880;
const MAILBOX_READ: usize = MAILBOX_BASE;
const MAILBOX_STATUS: usize = MAILBOX_BASE + 0x18;
const MAILBOX_WRITE: usize = MAILBOX_BASE + 0x20;
const MAILBOX_STATUS_WRITE: usize = MAILBOX_BASE + 0x38;

const MAILBOX_EMPTY: u32 = 1 << 30;
const MAILBOX_FULL: u32 = 1 << 31;
const PROPERTY_CHANNEL: u32 = 8;
const POLL_LIMIT: usize = 10_000_000;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const DEPTH: u32 = 32;

const TAG_SET_PHYSICAL_SIZE: u32 = 0x0004_8003;
const TAG_SET_VIRTUAL_SIZE: u32 = 0x0004_8004;
const TAG_SET_DEPTH: u32 = 0x0004_8005;
const TAG_SET_PIXEL_ORDER: u32 = 0x0004_8006;
const TAG_ALLOCATE_FRAMEBUFFER: u32 = 0x0004_0001;
const TAG_GET_PITCH: u32 = 0x0004_0008;

#[repr(C, align(16))]
struct PropertyMessage {
    words: [u32; 35],
}

static mut PROPERTY_MESSAGE: PropertyMessage = PropertyMessage { words: [0; 35] };

#[derive(Debug)]
pub enum MailboxError {
    WriteTimeout,
    ReadTimeout,
    InvalidResponse,
    FramebufferAllocationFailed,
    InvalidFramebufferAddress,
    InvalidFramebufferDimensions,
    InvalidFramebufferPitch,
}

pub struct FramebufferInfo {
    pub address: usize,
    pub width: usize,
    pub height: usize,
    pub pitch: usize,
    pub size: usize,
}

unsafe fn read_register(address: usize) -> u32 {
    unsafe { read_volatile(address as *const u32) }
}

unsafe fn write_register(address: usize, value: u32) {
    unsafe { write_volatile(address as *mut u32, value) }
}

fn mailbox_call(buffer_address: usize) -> Result<(), MailboxError> {
    if buffer_address & 0xF != 0 || buffer_address > u32::MAX as usize {
        return Err(MailboxError::InvalidResponse);
    }

    let message = (buffer_address as u32) | PROPERTY_CHANNEL;

    unsafe {
        for _ in 0..POLL_LIMIT {
            if read_register(MAILBOX_STATUS_WRITE) & MAILBOX_FULL == 0 {
                break;
            }
            core::hint::spin_loop();
        }

        if read_register(MAILBOX_STATUS_WRITE) & MAILBOX_FULL != 0 {
            return Err(MailboxError::WriteTimeout);
        }

        core::arch::asm!("dsb sy", options(nostack, preserves_flags));
        write_register(MAILBOX_WRITE, message);

        for _ in 0..POLL_LIMIT {
            if read_register(MAILBOX_STATUS) & MAILBOX_EMPTY == 0 {
                let response = read_register(MAILBOX_READ);

                if response == message {
                    core::arch::asm!("dsb sy", options(nostack, preserves_flags));
                    return Ok(());
                }
            }
            core::hint::spin_loop();
        }
    }

    Err(MailboxError::ReadTimeout)
}

pub fn allocate_framebuffer() -> Result<FramebufferInfo, MailboxError> {
    let message = addr_of_mut!(PROPERTY_MESSAGE);
    let words = unsafe { &mut (*message).words };

    words.fill(0);
    words[0] = 120;
    words[1] = 0;

    words[2..7].copy_from_slice(&[TAG_SET_PHYSICAL_SIZE, 8, 8, WIDTH, HEIGHT]);
    words[7..12].copy_from_slice(&[TAG_SET_VIRTUAL_SIZE, 8, 8, WIDTH, HEIGHT]);
    words[12..16].copy_from_slice(&[TAG_SET_DEPTH, 4, 4, DEPTH]);
    words[16..20].copy_from_slice(&[TAG_SET_PIXEL_ORDER, 4, 4, 0]);
    words[20..25].copy_from_slice(&[TAG_ALLOCATE_FRAMEBUFFER, 8, 4, 16, 0]);
    words[25..29].copy_from_slice(&[TAG_GET_PITCH, 4, 0, 0]);
    words[29] = 0;

    mailbox_call(message as usize)?;

    let words = unsafe { &(*message).words };

    if words[1] != 0x8000_0000
        || words[4] & 0x8000_0000 == 0
        || words[9] & 0x8000_0000 == 0
        || words[14] & 0x8000_0000 == 0
        || words[18] & 0x8000_0000 == 0
        || words[22] & 0x8000_0000 == 0
        || words[27] & 0x8000_0000 == 0
    {
        return Err(MailboxError::InvalidResponse);
    }

    let bus_address = words[23];
    let size = words[24] as usize;
    let pitch = words[28] as usize;

    if bus_address == 0 || size == 0 {
        return Err(MailboxError::FramebufferAllocationFailed);
    }

    let physical_address = (bus_address & 0x3FFF_FFFF) as usize;

    if physical_address == 0 {
        return Err(MailboxError::InvalidFramebufferAddress);
    }

    if pitch < WIDTH as usize * 4 || size < pitch * HEIGHT as usize {
        return Err(MailboxError::InvalidFramebufferPitch);
    }

    Ok(FramebufferInfo {
        address: physical_address,
        width: WIDTH as usize,
        height: HEIGHT as usize,
        pitch,
        size,
    })
}