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
mod console;
mod drivers;

use core::fmt::Write;
use core::panic::PanicInfo;
use graphics::framebuffer::Framebuffer;
use graphics::text::Console;
use graphics::text::console::{BLACK, GREEN, WHITE, YELLOW, RED};
use console::Logger;

core::arch::global_asm!(include_str!("../boot/aarch64/boot-pi4.S"));

#[unsafe(no_mangle)]
pub extern "C" fn kernel_main(fdt_address: usize) -> ! {
    match platform::bcm2711::mailbox::allocate_framebuffer() {
        Ok(info) => {
            let memory_discovery = memory::fdt::discover(fdt_address, &info);
            graphics::panic::initialize(info.address, info.width, info.height, info.pitch);
            let mut display = Framebuffer::new(info);
            display.clear(BLACK);

            let width = display.width();
            let height = display.height();

            let mut console = Console::new(&mut display);
            let mut logger = Logger::new(&mut console);

            logger.set_colors(GREEN, BLACK);
            let _ = writeln!(logger, "AMBORVYN DESKTOP");

            logger.set_colors(WHITE, BLACK);
            let _ = writeln!(logger, "--------------------------------");
            let _ = writeln!(logger, "[BOOT] Kernel entry reached");
            let _ = writeln!(logger, "[BOOT] BCM2711 platform detected");
            let _ = writeln!(logger, "[BOOT] Framebuffer initialized");
            let _ = writeln!(logger, "[INFO] Display: {} x {}", width, height);

            logger.set_colors(YELLOW, BLACK);
            let _ = writeln!(logger, "[INFO] Boot sequence active");
            let _ = writeln!(logger, "[BOOT] Initialization complete");
            let _ = writeln!(logger, "[BOOT] Loading Amborvyn Desktop...");

            let diagnostics_passed = startup::run(&mut logger, memory_discovery);

            if !diagnostics_passed {
                logger.set_colors(RED, BLACK);
                let _ = writeln!(logger, "[HALT] Kernel initialization aborted");

                loop {
                    core::hint::spin_loop();
                }
            }

            // arch::aarch64::exception::trigger_svc_test();

            logger.set_colors(GREEN, BLACK);

            drop(logger);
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
    loop {
        core::hint::spin_loop();
    }
}