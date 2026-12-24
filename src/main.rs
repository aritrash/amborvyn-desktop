/*
 * Filename: main.rs
 * Purpose: Provides the initial Amborvyn Desktop kernel entrypoint for Raspberry Pi 4.
 */

#![no_std]
#![no_main]

mod arch;
mod startup;
mod graphics;
mod platform;
mod memory;

use core::fmt::Write;
use core::panic::PanicInfo;
use graphics::framebuffer::Framebuffer;
use graphics::text::Console;
use graphics::text::console::{BLACK, GREEN, WHITE, YELLOW, RED};

core::arch::global_asm!(include_str!("../boot/aarch64/boot-pi4.S"));

#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(fdt_address: usize) -> ! {
    match platform::bcm2711::mailbox::allocate_framebuffer() {
        Ok(info) => {
            let memory_discovery = memory::fdt::discover(fdt_address, &info);
            let mut display = Framebuffer::new(info);
            display.clear(BLACK);

            let width = display.width();
            let height = display.height();

            let mut console = Console::new(&mut display);

            console.set_colors(GREEN, BLACK);
            let _ = writeln!(console, "AMBORVYN DESKTOP");
            console.set_colors(WHITE, BLACK);
            let _ = writeln!(console, "--------------------------------");
            let _ = writeln!(console, "[BOOT] Kernel entry reached");
            let _ = writeln!(console, "[BOOT] BCM2711 platform detected");
            let _ = writeln!(console, "[BOOT] Framebuffer initialized");
            let _ = writeln!(console, "[INFO] Display: {} x {}", width, height);
            console.set_colors(YELLOW, BLACK);
            let _ = writeln!(console, "[INFO] Boot sequence active");
            let _ = writeln!(console, "[BOOT] Initialization complete");
            let _ = writeln!(console, "[BOOT] Loading Amborvyn Desktop...");

            let diagnostics_passed = startup::run(&mut console, memory_discovery);

            if !diagnostics_passed {
                console.set_colors(RED, BLACK);
                let _ = writeln!(console, "[HALT] Kernel initialization aborted");

                loop {
                    core::hint::spin_loop();
                }
            }

            console.set_colors(GREEN, BLACK);

            drop(console);

            loop {
                core::hint::spin_loop();
            }
        }
        Err(_) => loop {
            core::hint::spin_loop();
        },
    }
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    loop { core::hint::spin_loop(); }
}