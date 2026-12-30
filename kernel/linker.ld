ENTRY(_start)

SECTIONS
{
    . = 0x22000000;

    /* wInd3x's hook always enters at offset 0: _start must come first. */
    .text : { KEEP(*(.text.start)) *(.text .text.*) }
    .rodata : ALIGN(4) { *(.rodata .rodata.*) }
    .data : ALIGN(4) { *(.data .data.*) }
    .bss : ALIGN(4) { *(.bss .bss.* COMMON) }

    _end = .;
    /* IRAM ends at 0x22040000. The screen image takes 320 * 240 * 2 bytes near the
       end, and the stack grows down from it. */
    _image = 0x2201A000;
    _stack_top = _image;
    /* Tables of the internal memory (storage.rs), up to 0x22018000. The stack
       has the 8 KB from there to the image. */
    _storage = 0x22009000;

    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
}

ASSERT(_start == 0x22000000, "_start must be at the load address")
ASSERT(SIZEOF(.bss) == 0, ".bss is not zeroed by _start")
ASSERT(. <= _storage, "image overlaps the storage tables")
