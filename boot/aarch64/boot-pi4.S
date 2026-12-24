/*
 * Filename: boot.S
 * Purpose: Establishes a minimal AArch64 EL1 environment on Raspberry Pi 4.
 */

.section .text.boot, "ax"
.global _start
.type _start, %function

_start:
    msr daifset, #0xf

    // Preserve the firmware-provided device-tree address.
    mov x20, x0

    // Only CPU0 executes the bring-up sequence.
    mrs x1, mpidr_el1
    and x1, x1, #0xff
    cbnz x1, .Lsecondary_halt

    // Determine the incoming exception level.
    mrs x1, CurrentEL
    cmp x1, #0x8
    b.eq .Lfrom_el2
    cmp x1, #0x4
    b.eq .Lat_el1
    b .Lhalt

.Lfrom_el2:
    // Configure EL2 for AArch64 EL1.
    mov x2, #0x80000000
    msr hcr_el2, x2
    msr cptr_el2, xzr

    mov x2, #3
    msr cnthctl_el2, x2
    msr cntvoff_el2, xzr

    // Enter EL1h with exceptions masked.
    mov x2, #0x3C5
    msr spsr_el2, x2
    adr x2, .Lat_el1
    msr elr_el2, x2
    isb
    eret

.Lat_el1:
    // Establish EL1 stack only after reaching EL1.
    msr spsel, #1
    isb

    ldr x1, =__stack_top
    mov sp, x1

    // Enable FP and Advanced SIMD for future Rust code.
    mov x1, #0x300000
    msr cpacr_el1, x1
    isb

    // Clear BSS.
    ldr x1, =__bss_start
    ldr x2, =__bss_end

.Lclear_bss:
    cmp x1, x2
    b.hs .Lbss_done
    str xzr, [x1], #8
    b .Lclear_bss

.Lbss_done:
    mov x0, x20
    bl kernel_main

.Lhalt:
    wfe
    b .Lhalt

.Lsecondary_halt:
    wfe
    b .Lsecondary_halt

.size _start, . - _start