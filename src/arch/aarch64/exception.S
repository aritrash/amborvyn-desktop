/*
 * Filename: exception.S
 * Purpose: Defines the AArch64 exception vector table and preserves processor registers on exception entry.
 */

.section .text.vectors, "ax"
.balign 2048

.global exception_vectors
.type exception_vectors, %function

exception_vectors:
    // Current EL with SP0
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124

    // Current EL with SPx
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124

    // Lower EL, AArch64
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124

    // Lower EL, AArch32
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124
    b exception_entry
    .space 124

.size exception_vectors, . - exception_vectors

.section .text, "ax"

.global exception_entry
.type exception_entry, %function

exception_entry:
    // Prevent asynchronous interrupts from nesting during exception handling.
    msr daifset, #0xF

    // Temporarily preserve the two registers needed to locate the exception stack.
    stp x16, x17, [sp, #-16]!
    mov x17, sp

    // Retrieve the current CPU's dedicated exception stack.
    mrs x16, tpidr_el1
    cbz x16, exception_no_percpu
    ldr x16, [x16, #16]
    cbz x16, exception_no_percpu

    // Switch stacks and allocate the aligned exception frame.
    mov sp, x16
    sub sp, sp, #288

    // Save x0-x15.
    stp x0, x1, [sp, #0]
    stp x2, x3, [sp, #16]
    stp x4, x5, [sp, #32]
    stp x6, x7, [sp, #48]
    stp x8, x9, [sp, #64]
    stp x10, x11, [sp, #80]
    stp x12, x13, [sp, #96]
    stp x14, x15, [sp, #112]

    // Recover and save the original x16 and x17.
    ldr x16, [x17, #0]
    str x16, [sp, #128]
    ldr x16, [x17, #8]
    str x16, [sp, #136]

    // Save x18-x30.
    stp x18, x19, [sp, #144]
    stp x20, x21, [sp, #160]
    stp x22, x23, [sp, #176]
    stp x24, x25, [sp, #192]
    stp x26, x27, [sp, #208]
    stp x28, x29, [sp, #224]
    str x30, [sp, #240]

    // Preserve the interrupted stack pointer.
    add x16, x17, #16
    str x16, [sp, #248]

    // Capture architectural exception state.
    mrs x16, esr_el1
    str x16, [sp, #256]
    mrs x16, elr_el1
    str x16, [sp, #264]
    mrs x16, far_el1
    str x16, [sp, #272]
    mrs x16, spsr_el1
    str x16, [sp, #280]

    // Pass ESR, ELR, FAR, SPSR and the complete exception frame.
    ldr x0, [sp, #256]
    ldr x1, [sp, #264]
    ldr x2, [sp, #272]
    ldr x3, [sp, #280]
    mov x4, sp
    bl rust_exception_handler

exception_halt:
    wfe
    b exception_halt

exception_no_percpu:
    // A missing per-CPU pointer is a fatal initialization failure.
    wfe
    b exception_no_percpu

.size exception_entry, . - exception_entry