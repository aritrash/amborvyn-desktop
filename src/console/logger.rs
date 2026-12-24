/*
 * Filename: logger.rs
 * Purpose: Provides a formatting-compatible logging adapter over the HDMI framebuffer console.
 */

use core::fmt::{self, Write};
use crate::graphics::text::Console;
use crate::graphics::text::console::{BLACK, GREEN, RED, WHITE, YELLOW};

pub struct Logger<'console, 'framebuffer> {
    console: &'console mut Console<'framebuffer>,
}

impl<'console, 'framebuffer> Logger<'console, 'framebuffer> {
    pub fn new(console: &'console mut Console<'framebuffer>) -> Self {
        Self { console }
    }

    pub fn set_colors(&mut self, foreground: u32, background: u32) {
        self.console.set_colors(foreground, background);
    }

    pub fn info(&mut self, message: &str) {
        self.console.set_colors(WHITE, BLACK);
        let _ = writeln!(self, "[INFO] {}", message);
    }

    pub fn success(&mut self, message: &str) {
        self.console.set_colors(GREEN, BLACK);
        let _ = writeln!(self, "[PASS] {}", message);
    }

    pub fn warning(&mut self, message: &str) {
        self.console.set_colors(YELLOW, BLACK);
        let _ = writeln!(self, "[WARN] {}", message);
    }

    pub fn error(&mut self, message: &str) {
        self.console.set_colors(RED, BLACK);
        let _ = writeln!(self, "[ERROR] {}", message);
    }
}

impl Write for Logger<'_, '_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.console.write_str(text)
    }
}