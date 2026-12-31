#!/usr/bin/env bash
# Makes draky.port, for the folder Ports of the iPod, from your own copy of the
# game "Draky and the Twilight Castle". Nothing of the game comes with this.
#
# usage: build-draky.sh GAME.apk FONT.ttf NEW_FOLDER
#
# FONT: Roboto Regular, that of Android. NEW_FOLDER: for everything it makes.
# Needs jadx (or JADX=path), unzip, ffmpeg, python3 with Pillow, and what
# setup.sh installs. Run ../../build.sh once before: it makes the MP3 decoder.
set -euo pipefail

[ $# = 3 ] || { sed -n '5,9s/^# \?//p' "$0"; exit 1; }
APK="$(realpath "$1")" FONT="$(realpath "$2")"
HERE="$(cd "$(dirname "$0")" && pwd)"
PORT="$HERE/../port"
MAD="$HERE/../../kernel/target/mad/libmad.a"
export ARM="$HOME/arm-tools/usr/bin/arm-none-eabi"
JADX="$(realpath "$(command -v "${JADX:-jadx}")")"
[ -e "$MAD" ] || { echo "Run build.sh first: there is no $MAD" >&2; exit 1; }
mkdir "$3" # it must not exist
cd "$3"
mkdir dex obj

# The code to C, while jadx takes the resources out
unzip -q "$APK" classes.dex -d dex
python3 -I "$HERE/dex2c.py" dex/classes.dex gen Lcom/joycogames/ --native \
    GraphicsSupport.loadImage__I_I_colorFilter_Z colorFilter.getFilteredBitmap \
    Engine.refreshScreen gameState.initTouchButtons Engine.waitFrame > dex2c.log 2>&1 &
TRANSLATE=$!
# jadx complains of some methods; only the resources and two tables are used
"$JADX" -j 4 --show-bad-code --no-debug-info -d src "$APK" > jadx.log 2>&1 || true
CODE=src/sources/com/joycogames/vampy
python3 -I "$HERE/pack.py" src $CODE/MyImageReferences.java $CODE/R.java "$FONT" draky.pak
wait $TRANSLATE || { tail dex2c.log >&2; exit 1; }

export FLAGS="-std=gnu17 -mcpu=arm926ej-s -marm -mfloat-abi=soft -O2 -w -Wno-error=incompatible-pointer-types -ffreestanding
    -fno-strict-aliasing -fno-builtin-memcpy -fno-tree-loop-distribute-patterns
    -ffunction-sections -fdata-sections -Igen -I$HERE -I$PORT"
compile() {
    printf '%s\0' "$@" | xargs -0 -P "$(nproc)" -I{} \
        sh -c '"$ARM-gcc" $FLAGS -c "$1" -o "obj/$(basename "$1" .c).o"' _ {}
}
link() {
    LC_ALL=C "$ARM-gcc" -nostdlib -Wl,--gc-sections -T "$PORT/port.ld" "$@" obj/*.o "$MAD" -lgcc -o game.elf
}
compile gen/*.c "$HERE"/{rt,android,mixer,draky}.c "$PORT/port.c"

# What the game mentions of Android and never calls
{ link -Wl,--no-gc-sections 2>&1 || true; } | sed -n "s/.*undefined reference to .\(N_[A-Za-z0-9_]*\).*/\1/p" | sort -u > undefined
python3 -I "$HERE/stubs.py" gen/natives.txt undefined > stubs.c
compile stubs.c
link

"$ARM-objcopy" -O binary game.elf game.bin
python3 -I "$PORT/blob.py" Draky game.bin draky.pak draky.port
ls -l draky.port
