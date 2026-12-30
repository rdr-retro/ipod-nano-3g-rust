/* Where the system runs a port: see kernel/src/port.rs. */
SECTIONS
{
    . = 0x08C00000;
    .text : { KEEP(*(.start)) *(.text .text.*) *(.rodata .rodata.*) . = ALIGN(8); }
    .data : { *(.data .data.*) . = ALIGN(8); }
    .bss (NOLOAD) : { _bss = .; *(.bss .bss.* COMMON) . = ALIGN(8); _end = .; }
    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) *(.comment) *(.ARM.attributes) }
}
ASSERT(_end <= 0x08E00000, "the port is too big")
