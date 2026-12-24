/*
 * Filename: framebuffer.rs
 * Purpose: Provides basic pixel and screen operations for the Raspberry Pi 4 framebuffer.
 */

use crate::platform::bcm2711::mailbox::FramebufferInfo;
use core::ptr::write_volatile;

pub struct Framebuffer {
    info: FramebufferInfo,
}

impl Framebuffer {
    pub fn new(info: FramebufferInfo) -> Self {
        Self { info }
    }

    pub fn width(&self) -> usize {
        self.info.width
    }

    pub fn height(&self) -> usize {
        self.info.height
    }

    pub fn pitch(&self) -> usize {
        self.info.pitch
    }

    pub fn clear(&mut self, color: u32) {
        for y in 0..self.info.height {
            for x in 0..self.info.width {
                self.put_pixel(x, y, color);
            }
        }
        unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)); }
    }

    pub fn put_pixel(&mut self, x: usize, y: usize, color: u32) {
        if x >= self.info.width || y >= self.info.height {
            return;
        }

        let address = self.info.address + y * self.info.pitch + x * 4;
        unsafe { write_volatile(address as *mut u32, color); }
    }

    pub fn fill_rect(&mut self, x: usize, y: usize, width: usize, height: usize, color: u32) {
        let x_end = x.saturating_add(width).min(self.info.width);
        let y_end = y.saturating_add(height).min(self.info.height);

        for row in y..y_end {
            for column in x..x_end {
                self.put_pixel(column, row, color);
            }
        }
    }

    pub fn scroll_up(&mut self, rows: usize, color: u32) {
        if rows == 0 {
            return;
        }

        let rows = rows.min(self.info.height);
        let words_per_row = self.info.pitch / 4;
        let base = self.info.address as *mut u32;
        let remaining_rows = self.info.height - rows;

        // Copy upward, from top to bottom, so overlapping regions remain safe.
        for y in 0..remaining_rows {
            for x in 0..words_per_row {
                unsafe {
                    let source = base.add((y + rows) * words_per_row + x);
                    let destination = base.add(y * words_per_row + x);
                    let pixel = core::ptr::read_volatile(source);
                    core::ptr::write_volatile(destination, pixel);
                }
            }
        }

        // Clear the newly exposed bottom rows.
        for y in remaining_rows..self.info.height {
            for x in 0..self.info.width {
                self.put_pixel(x, y, color);
            }
        }

        unsafe {
            core::arch::asm!("dsb sy", options(nostack, preserves_flags));
        }
    }
}