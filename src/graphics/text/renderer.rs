/*
 * Filename: renderer.rs
 * Purpose: Rasterises 8x8 bitmap glyphs onto the Raspberry Pi framebuffer.
 */

use super::font::{BitmapFont, FONT_HEIGHT, FONT_WIDTH};
use crate::graphics::framebuffer::Framebuffer;

pub struct TextRenderer<'a> {
    framebuffer: &'a mut Framebuffer,
    font: BitmapFont,
    scale: usize,
}

impl<'a> TextRenderer<'a> {
    pub fn new(framebuffer: &'a mut Framebuffer, scale: usize) -> Self {
        Self { framebuffer, font: BitmapFont::new(), scale: scale.max(1) }
    }

    pub fn cell_width(&self) -> usize { FONT_WIDTH * self.scale }

    pub fn cell_height(&self) -> usize { FONT_HEIGHT * self.scale }

    pub fn draw_char(&mut self, x: usize, y: usize, character: char, foreground: u32, background: u32) {
        let glyph = self.font.glyph_or_fallback(character);
        for (row, bits) in glyph.iter().enumerate() {
            for column in 0..FONT_WIDTH {
                let color = if bits & (1 << column) != 0 { foreground } else { background };
                let px = x.saturating_add(column * self.scale);
                let py = y.saturating_add(row * self.scale);
                for dy in 0..self.scale {
                    for dx in 0..self.scale {
                        self.framebuffer.put_pixel(px.saturating_add(dx), py.saturating_add(dy), color);
                    }
                }
            }
        }
    }
}