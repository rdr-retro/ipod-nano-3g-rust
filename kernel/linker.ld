ENTRY(_start)

/* Memory map
   0x08000000  system: code, constants and variables, cached
   0x09E00000  top of the stack, then the sound buffers (not cached)
   0x09FFC000  page table
   0x22000000  what is loaded: boot.s and the system, which it moves away
   0x22000000  after that, the jumps for exceptions
   0x22006000  tables of the internal memory (storage.rs), 72 KB
   0x2201A000  screen image, 320 * 240 * 2 bytes
   0x2203F800  list of sound blocks, 2 KB
   The internal memory is not cached: the NAND and DMA controllers use it. */
SECTIONS
{
    /* wInd3x's hook always enters at offset 0. */
    .boot 0x22000000 : { KEEP(*(.text.start)) . = ALIGN(4); }
    _system_load = LOADADDR(.boot) + SIZEOF(.boot);

    .system 0x08000000 : AT(_system_load)
    {
        _system = .;
        *(.text .text.*)
        . = ALIGN(4);
        *(.rodata .rodata.*)
        . = ALIGN(4);
        *(.data .data.*)
        . = ALIGN(4);
        _system_end = .;
    }
    .bss (NOLOAD) : { *(.bss .bss.* COMMON) . = ALIGN(4); _bss_end = .; }

    _size = SIZEOF(.boot) + SIZEOF(.system);
    _stack_top = 0x09E00000;
    _storage = 0x22006000;
    _image = 0x2201A000;
    _blocks = 0x2203F800;

    /DISCARD/ : { *(.ARM.exidx*) *(.ARM.extab*) }
}

ASSERT(_start == 0x22000000, "_start must be at the load address")
/* The bootrom refuses more than 128 KB, with 2 KB of header. */
ASSERT(_size < 0x1F700, "image too big to be loaded")
/* usb.rs has its memory from there on. */
ASSERT(_bss_end < 0x08380000, "too many variables")
