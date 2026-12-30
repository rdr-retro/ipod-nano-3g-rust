ENTRY(_start)

SECTIONS
{
    . = 0x22000000;

    /* wInd3x's hook always enters at offset 0: _start must come first. */
    .text : { KEEP(*(.text.start)) *(.text .text.*) }
    .rodata : ALIGN(4) { *(.rodata .rodata.*) }
    .data : ALIGN(4) { *(.data .data.*) }
    .bss : ALIGN(4) { *(.bss .bss.* COMMON) }

    _stack_top = 0x22020000; /* top of IRAM0 */

    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
}

ASSERT(_start == 0x22000000, "_start must be at the load address")
ASSERT(SIZEOF(.bss) == 0, ".bss is not zeroed by _start")
ASSERT(. < 0x22018000, "image too close to the stack")
