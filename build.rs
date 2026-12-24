/*
 * Filename: build.rs
 * Purpose: Configures the Raspberry Pi 4 linker script and boot assembly dependencies.
 */

use std::{env, path::PathBuf};

fn main() {
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let linker = root.join("linker/pi4.ld");
    let boot = root.join("boot/aarch64/boot-pi4.S");
    let exception = root.join("src/arch/aarch64/exception.S");

    println!("cargo:rustc-link-arg=-T{}", linker.display());
    println!("cargo:rerun-if-changed={}", linker.display());
    println!("cargo:rerun-if-changed={}", boot.display());
    println!("cargo:rerun-if-changed={}", exception.display());
}