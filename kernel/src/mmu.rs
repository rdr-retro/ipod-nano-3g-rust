//! Memory map of the processor. Everything keeps its address. The external
//! memory is cached, and can also be seen without cache 256 MB higher up.

/// Add to an address of the external memory to skip the cache.
pub const UNCACHED: u32 = 0x1000_0000;

const TABLE: u32 = 0x09FF_C000;

pub fn start() {
    const PLAIN: u32 = 0xC12; // 1 MB section, full access
    const CACHED: u32 = PLAIN | 0xC;
    for i in 0..4096u32 {
        let entry = match i {
            // Exceptions jump to address 0: the start of the internal memory.
            0 => 0x2200_0000 | PLAIN,
            0x080..0x0A0 => i << 20 | CACHED,
            0x180..0x1A0 => ((i << 20) - UNCACHED) | PLAIN,
            _ => i << 20 | PLAIN,
        };
        crate::hw::wr(TABLE + 4 * i, entry);
    }
    // SAFETY: every address in use means the same before and after.
    unsafe {
        core::arch::asm!(
            "mcr p15, 0, {zero}, c7, c7, 0",  // invalidate both caches
            "mcr p15, 0, {zero}, c7, c10, 4", // drain the write buffer
            "mcr p15, 0, {zero}, c8, c7, 0",  // forget old translations
            "mcr p15, 0, {table}, c2, c0, 0",
            "mcr p15, 0, {domain}, c3, c0, 0",
            "mrc p15, 0, {t}, c1, c0, 0",
            "bic {t}, {t}, #0x2",    // no alignment faults, as until now
            "bic {t}, {t}, #0x2000", // exceptions at address 0
            "orr {t}, {t}, #0x1000", // instruction cache
            "orr {t}, {t}, #0x5",    // data cache and MMU
            "mcr p15, 0, {t}, c1, c0, 0",
            "nop",
            "nop",
            zero = in(reg) 0,
            table = in(reg) TABLE,
            domain = in(reg) 1,
            t = out(reg) _,
            options(nostack),
        );
    }
}
