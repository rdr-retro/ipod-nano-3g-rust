#!/usr/bin/env bash
# Build the Rust kernel and wrap it in a DFU image for wInd3x.
# FORMAT=1 makes the one that erases everything: only to be loaded through USB.
# WRITE=1 ./build.sh lets it write to the internal memory; otherwise it cannot.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
BIN="$HOME/arm-tools/usr/bin/arm-none-eabi"
ELF="${CARGO_TARGET_DIR:-target}"/armv5te-none-eabi/release/kernel

cd "$ROOT/kernel"

# The MP3 decoder, in C and assembly
OUT=target/mad
if [ ! -e "$OUT/libmad.a" ] || [ -n "$(find mad "$0" -newer "$OUT/libmad.a" 2>/dev/null)" ]; then
    rm -rf "$OUT"
    mkdir -p "$OUT"
    for f in mad/*.c mad/*.S; do
        "$BIN-gcc" -mcpu=arm926ej-s -marm -O2 -ffreestanding -w -ffunction-sections -fdata-sections \
            -Imad -Imad/include -c "$f" -o "$OUT/$(basename "$f").o"
    done
    "$BIN-ar" rcs "$OUT/libmad.a" "$OUT"/*.o
fi

# Rockbox's driver for the internal memory
"$BIN-gcc" -mcpu=arm926ej-s -marm -Os -std=gnu99 -ffreestanding -w -ffunction-sections -fdata-sections \
    -Iwhimory/compat -Iwhimory -c whimory/nand-nano3g.c -o target/nand.o
"$BIN-gcc" -mcpu=arm926ej-s -marm -Os -std=gnu99 -ffreestanding -w -ffunction-sections -fdata-sections \
    -Iwhimory/compat -Iwhimory -c whimory/ftl-nano3g.c -o target/ftl.o
rm -f target/libwhimory.a
# Copying and filling memory, eight words at a time. It is given to the
# linker as an object: from a library it would not replace Rust's.
for f in memcpy memmove memset names; do
    "$BIN-gcc" -mcpu=arm926ej-s -marm -Imemory -c "memory/$f.S" -o "target/$f.o"
done
"$BIN-ld" -r target/memcpy.o target/memmove.o target/memset.o target/names.o -o target/memory.o
# What unpacks the system. It cannot call memcpy() nor memset().
"$BIN-gcc" -mcpu=arm926ej-s -marm -Os -std=gnu99 -ffreestanding -Wall -fno-tree-loop-distribute-patterns \
    -fno-jump-tables -c src/inflate.c -o target/inflate.o
"$BIN-ar" rcs target/libwhimory.a target/nand.o target/ftl.o target/inflate.o

RUSTC_BOOTSTRAP=1 cargo build --release ${WRITE:+--features write} ${FORMAT:+--features format}
"$BIN-objcopy" -O binary "$ELF" target/plain.bin
LOAD="$("$BIN-nm" "$ELF" | awk '$3 == "_system_load" { print $1 }')"
python3 "$ROOT/tools/squeeze.py" target/plain.bin "$(printf %x $((0x$LOAD - 0x22000000)))" kernel.bin

# The CPU is ARMv5TE: refuse to ship instructions it cannot execute.
if "$BIN-objdump" -d "$ELF" | grep -wE 'movw|movt|yield|dmb|dsb|isb|ubfx|sbfx|bfi|bfc|uxtb|uxth|sxtb|sxth|rev|ldrex|strex'; then
    echo "ERROR: ARMv6+ instructions in the binary" >&2
    exit 1
fi

"$ROOT/research/wInd3x/wInd3x" makedfu kernel.bin hello.dfu -k n3g -e 0
# The same, to install it from the iPod itself
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)"
[ -n "${FORMAT:-}" ] || python3 "$ROOT/tools/pack.py" system kernel.bin "Sistema $VERSION" target/Sistema.n3g
ls -l kernel.bin hello.dfu
