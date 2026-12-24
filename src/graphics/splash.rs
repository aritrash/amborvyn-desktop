/*
 * Filename: splash.rs
 * Purpose: Renders the embedded Amborvyn Desktop RGB888 splash image.
 */

use crate::graphics::framebuffer::Framebuffer;

const SPLASH_WIDTH: usize = 1280;
const SPLASH_HEIGHT: usize = 720;
const SPLASH_BYTES_PER_PIXEL: usize = 3;

static SPLASH_IMAGE: &[u8] = include_bytes!("../../assets/branding/amborvyn_splash.rgb");

const _: [(); SPLASH_WIDTH * SPLASH_HEIGHT * SPLASH_BYTES_PER_PIXEL] = [(); SPLASH_IMAGE.len()];

pub fn draw(framebuffer: &mut Framebuffer) {
    if framebuffer.width() != SPLASH_WIDTH || framebuffer.height() != SPLASH_HEIGHT {
        return;
    }

    for y in 0..SPLASH_HEIGHT {
        for x in 0..SPLASH_WIDTH {
            let index = (y * SPLASH_WIDTH + x) * SPLASH_BYTES_PER_PIXEL;
            let red = SPLASH_IMAGE[index] as u32;
            let green = SPLASH_IMAGE[index + 1] as u32;
            let blue = SPLASH_IMAGE[index + 2] as u32;

            let color = (red << 16) | (green << 8) | blue;
            framebuffer.put_pixel(x, y, color);
        }
    }
}