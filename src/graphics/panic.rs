/*
 * Filename: panic.rs
 * Purpose: Renders the Amborvyn kernel panic screen with architectural exception diagnostics.
 */

use core::ptr::write_volatile;
use core::fmt::Write;
use crate::graphics::text::font::BitmapFont;

const WIDTH: usize = 1280;
const HEIGHT: usize = 720;
const BYTES_PER_PIXEL: usize = 4;
const BACKGROUND: &[u8] = include_bytes!("../../assets/branding/amborvyn-panic.rgb");
const WHITE: u32 = 0x00FFFFFF;
const RED: u32 = 0x00FF5555;
const GREY: u32 = 0x00B8C4D0;
const PANEL: u32 = 0x00101828;
const FONT_SCALE: usize = 3;

static mut FRAMEBUFFER_ADDRESS: usize = 0;
static mut FRAMEBUFFER_PITCH: usize = 0;
static mut FRAMEBUFFER_WIDTH: usize = 0;
static mut FRAMEBUFFER_HEIGHT: usize = 0;

pub fn initialize(address: usize, width: usize, height: usize, pitch: usize) {
    unsafe {
        FRAMEBUFFER_ADDRESS = address;
        FRAMEBUFFER_WIDTH = width;
        FRAMEBUFFER_HEIGHT = height;
        FRAMEBUFFER_PITCH = pitch;
    }
}

fn pixel(address: usize, color: u32) {
    unsafe { write_volatile(address as *mut u32, color); }
}

fn put_pixel(x: usize, y: usize, color: u32) {
    let address;
    let pitch;
    unsafe {
        address = FRAMEBUFFER_ADDRESS;
        pitch = FRAMEBUFFER_PITCH;
    }
    if x < WIDTH && y < HEIGHT {
        pixel(address + y * pitch + x * BYTES_PER_PIXEL, color);
    }
}

fn fill_rect(x: usize, y: usize, width: usize, height: usize, color: u32) {
    for row in y..(y + height).min(HEIGHT) {
        for column in x..(x + width).min(WIDTH) {
            put_pixel(column, row, color);
        }
    }
}

fn draw_char(x: usize, y: usize, character: char, color: u32) {
    let font = BitmapFont::new();
    let glyph = font.glyph_or_fallback(character);
    for row in 0..8 {
        for column in 0..8 {
            if glyph[row] & (1 << column) != 0 {
                fill_rect(x + column * FONT_SCALE, y + row * FONT_SCALE, FONT_SCALE, FONT_SCALE, color);
            }
        }
    }
}

struct PanicText {
    x: usize,
    y: usize,
    color: u32,
}

impl PanicText {
    fn new(x: usize, y: usize, color: u32) -> Self {
        Self { x, y, color }
    }

    fn line(&mut self, text: &str) {
        let _ = writeln!(self, "{}", text);
    }
}

impl Write for PanicText {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        for character in text.chars() {
            if character == '\n' {
                self.x = 80;
                self.y += 32;
            } else {
                draw_char(self.x, self.y, character, self.color);
                self.x += 24;
            }
        }
        Ok(())
    }
}

fn exception_name(esr: u64) -> &'static str {
    match (esr >> 26) & 0x3F {
        0x00 => "Unknown exception",
        0x01 => "Trapped WFI or WFE",
        0x07 => "Trapped SIMD or FP instruction",
        0x15 => "SVC instruction from AArch64",
        0x20 => "Instruction Abort from lower EL",
        0x21 => "Instruction Abort from same EL",
        0x24 => "Data Abort from lower EL",
        0x25 => "Data Abort from same EL",
        0x2F => "SError interrupt",
        _ => "Other architectural exception",
    }
}

pub fn render() {
    render_exception(0, 0, 0, 0);
}

pub fn render_exception(esr: u64, elr: u64, far: u64, spsr: u64) {
    let address;
    let pitch;
    let width;
    let height;
    unsafe {
        address = FRAMEBUFFER_ADDRESS;
        pitch = FRAMEBUFFER_PITCH;
        width = FRAMEBUFFER_WIDTH;
        height = FRAMEBUFFER_HEIGHT;
    }

    if address == 0 || width != WIDTH || height != HEIGHT || pitch < WIDTH * BYTES_PER_PIXEL { return; }

    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let source = (y * WIDTH + x) * 3;
            let red = BACKGROUND[source] as u32;
            let green = BACKGROUND[source + 1] as u32;
            let blue = BACKGROUND[source + 2] as u32;
            put_pixel(x, y, (red << 16) | (green << 8) | blue);
        }
    }

    // fill_rect(48, 282, 850, 390, PANEL);

    let mut heading = PanicText::new(80, 314, RED);
    heading.line("KERNEL PANIC");

    let mut details = PanicText::new(80, 384, WHITE);
    details.line("AMBORVYN KERNEL EXCEPTION");
    details.line(exception_name(esr));

    let mut registers = PanicText::new(80, 464, GREY);
    let _ = writeln!(registers, "ESR : 0x{:016X}", esr);
    let _ = writeln!(registers, "ELR : 0x{:016X}", elr);
    let _ = writeln!(registers, "FAR : 0x{:016X}", far);
    let _ = writeln!(registers, "SPSR: 0x{:016X}", spsr);

    unsafe { core::arch::asm!("dsb sy", options(nostack, preserves_flags)); }
}