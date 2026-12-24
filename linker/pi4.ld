/*
 * Filename: pi4.ld
 * Purpose: Defines the initial physical memory layout for Amborvyn Desktop on Raspberry Pi 4.
 */

ENTRY(_start)

SECTIONS
{
    . = 0x80000;
    __kernel_start = .;

    .text : ALIGN(16)
    {
        KEEP(*(.text.boot))
        *(.text .text.*)
    }

    .rodata : ALIGN(16)
    {
        *(.rodata .rodata.*)
    }

    .data : ALIGN(16)
    {
        *(.data .data.*)
    }

    .bss (NOLOAD) : ALIGN(16)
    {
        __bss_start = .;
        *(.bss .bss.*)
        *(COMMON)
        __bss_end = .;
    }

    . = ALIGN(16);

    .stacks (NOLOAD) :
    {
        . += 0x10000;
        __stack_top = .;
    }

    __kernel_end = .;

    /DISCARD/ :
    {
        *(.comment)
        *(.note*)
        *(.eh_frame*)
    }
}