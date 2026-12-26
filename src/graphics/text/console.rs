/*
 * Filename: console.rs
 * Purpose: Provides an automatically scrolling framebuffer-backed text console.
 */

use core::fmt::{self, Write};
use super::renderer::TextRenderer;
use crate::graphics::framebuffer::Framebuffer;

pub const BLACK: u32 = 0x00000000;
pub const WHITE: u32 = 0x00FFFFFF;
pub const GREEN: u32 = 0x0000FF00;
pub const RED: u32 = 0x00FF0000;
pub const YELLOW: u32 = 0x00FFFF00;
pub const GRAY: u32 = 0x00A0A0A0;

const SCALE: usize = 2;
const CELL_WIDTH: usize = 8 * SCALE;
const CELL_HEIGHT: usize = 8 * SCALE;
const LINE_SPACING: usize = 4;
const LINE_HEIGHT: usize = CELL_HEIGHT + LINE_SPACING;

pub struct Console<'a> {
    framebuffer: &'a mut Framebuffer,
    cursor_x: usize,
    cursor_y: usize,
    foreground: u32,
    background: u32,
}

impl<'a> Console<'a> {
    pub fn new(framebuffer: &'a mut Framebuffer) -> Self {
        Self {
            framebuffer,
            cursor_x: 0,
            cursor_y: 0,
            foreground: WHITE,
            background: BLACK,
        }
    }

    pub fn set_colors(&mut self, foreground: u32, background: u32) {
        self.foreground = foreground;
        self.background = background;
    }

    fn columns(&self) -> usize {
        self.framebuffer.width() / CELL_WIDTH
    }

    fn ensure_visible(&mut self) {
        let height = self.framebuffer.height();

        while self.cursor_y + CELL_HEIGHT > height {
            self.framebuffer.scroll_up(LINE_HEIGHT, self.background);
            self.cursor_y = self.cursor_y.saturating_sub(LINE_HEIGHT);
        }
    }

    fn newline(&mut self) {
        self.cursor_x = 0;
        self.cursor_y = self.cursor_y.saturating_add(LINE_HEIGHT);
        self.ensure_visible();
    }

    fn put_char(&mut self, character: char) {
        match character {
            '\n' => self.newline(),
            '\r' => self.cursor_x = 0,
            '\t' => {
                let next = (self.cursor_x + 4) & !3;
                self.cursor_x = next.min(self.columns());

                if self.cursor_x >= self.columns() {
                    self.newline();
                }
            }
            character => {
                if self.cursor_x >= self.columns() {
                    self.newline();
                }

                self.ensure_visible();

                let mut renderer = TextRenderer::new(self.framebuffer, SCALE);
                renderer.draw_char(
                    self.cursor_x * CELL_WIDTH,
                    self.cursor_y,
                    character,
                    self.foreground,
                    self.background,
                );

                self.cursor_x += 1;
            }
        }
    }
}

impl Write for Console<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for character in text.chars() {
            let character = if character.is_ascii() { character } else { '?' };
            self.put_char(character);
        }

        Ok(())
    }
}