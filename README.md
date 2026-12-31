# iPod Nano 3G (MB245/A1236) Bare-Metal Rust Firmware

- Phase 1: Hello World on the physical screen. Working on hardware (commit `99da25b`).
- Phase 2: click wheel, five buttons and hold switch. Working on hardware (commit `4cb0a12`).
- Phase 3: tiny operating system, about 130 KB (78 KB compressed), loaded into RAM, or installed in the boot chip. Both work on hardware.
  - Top bar with a battery icon. Its accuracy is not checked yet.
  - Main menu split in two: list on the left, picture on the right.
  - Settings: brightness, light timeout, wheel speed, about. Kept in `AJUSTES.N3G`,
    and what each port saves in `Ports/NAME.SAV`. Working on hardware.
  - USB disk that can be written from the computer. Working on hardware.
  - Turns off: from the menu, holding PLAY, or alone. Working on hardware.
  - Power: the processor stops when there is nothing to do, and the panel when the light is
    off. `BATERIA.N3G` keeps the voltage every 10 minutes (`tools/battery.py` reads it).
    How much it helps has not been measured yet.
  - Update: installs `Sistema.n3g`, copied to the disk, in the boot chip. Working on hardware.
  - Music: every MP3 on the disk, sorted by title (2000 at most), without iTunes. Plays them
    through the headphones, with volume, pause, next and previous. Working on hardware.
    Other formats (AAC, ALAC, WAV) do not play yet. This model has no speaker:
    without headphones, the music goes to the buzzer as an experiment (not checked yet).

## Hardware Identification

| Item | Value | Source |
|------|-------|--------|
| Model | iPod Nano 3rd Generation | USB ID `05ac:1262` confirms "Apple, Inc. iPod Nano 3.Gen" |
| Apple Part | MB245 | User-specified |
| Board | A1236 | AppleDB / Rockbox |
| SoC | Samsung S5L8702 | Rockbox `ipodnano3g.h`, freemyipod Hardware wiki |
| CPU | ARM926EJ-S (ARMv5TE) @ 216 MHz | Rockbox, Apple Wiki |
| RAM | 32 MiB SDRAM @ 0x08000000 | Rockbox, freemyipod Linux4Nano report |
| IRAM | 256 KiB @ 0x22000000 | Rockbox `borocode/nano3g-rockbox-research` |
| NAND | 4/8 GiB (Micron/Samsung/Hynix) | freemyipod, Rockbox |
| NOR (SPI) | 1 MiB SST25VF080B | freemyipod Hardware wiki |
| LCD | 320x240, 16-bit RGB565, 2.0" TFT | Rockbox `ipodnano3g.h` |
| LCD Controller | S5L8702 LCD interface @ 0x38300000 | Rockbox `s5l87xx.h` |
| LCD Panel | ILI9327-compatible (type 0xb3/0xc4/0xd5/0xe6/0x58) | Rockbox `lcd-nano3g.c` |
| USB | DesignWare OTG | Rockbox `ipodnano3g.h` |
| USB PID (DFU) | 05ac:1223 | wInd3x `pkg/devices/devices.go` |
| USB PID (Disk) | 05ac:1262 | wInd3x `pkg/devices/devices.go` |
| PMU | Dialog D1671B | freemyipod teardown |
| Audio | Wolfson WM1870 | Rockbox config |

## Compatibility: wInd3x

wInd3x (`github.com/freemyipod/wInd3x`) supports **Nano 3G** with the **wInd3x** bootrom/DFU exploit:
- Haxed DFU: YES
- Exploit: Temporary, RAM-only, no permanent modification
- Method: `wInd3x haxdfu` then `wInd3x run <image.dfu>`

The exploit is **tethered** — it lasts until the next reboot. The original firmware remains intact.

## Toolchain

All tools installed without sudo (local downloads):

| Tool | Version | Location |
|------|---------|----------|
| Rust | 1.100.1 | `~/.cargo/bin` |
| Go | 1.24.1 | `~/go` |
| ARM binutils | 2.45.50 | `~/arm-tools/usr/bin` |
| ARM gcc | 14.2.1 | `~/arm-tools/usr/bin` |
| libusb-1.0 | 1.0.27 (static) | `~/libusb` |
| wInd3x | built from source | `research/wInd3x/wInd3x` |

Rust target: `armv5te-none-eabi` (`#![no_std]`, `#![no_main]`). The CPU is ARMv5TE, so
ARMv7 targets do not work. It is a tier 3 target: `core` is built from `rust-src`, and
`build.sh` sets `RUSTC_BOOTSTRAP=1` to allow that on stable.

## Project Structure

```
ipod-nano-3g-rust/
├── setup.sh         # Dependency installation script
├── build.sh         # Kernel compilation script
├── detect.sh        # USB iPod detection script
├── boot.sh          # DFU kernel loader script
├── restore.sh       # Recovery info (no action needed)
├── README.md        # This file
├── kernel/
│   ├── Cargo.toml
│   ├── build.rs     # Passes linker.ld to the linker
│   ├── linker.ld    # Memory map
│   ├── whimory/     # NAND driver and flash translation layer, from Rockbox (C)
│   ├── memory/      # memcpy, memmove and memset, from Rockbox (assembly)
│   ├── mad/         # libmad, the MP3 decoder (C and assembly, GPLv2 or later)
│   └── src/
│       ├── boot.s     # First code: turns on the external memory and moves the system there
│       ├── main.rs    # Startup and main loop
│       ├── mmu.rs     # Memory map and caches
│       ├── hw.rs      # Register access, clocks, timer, GPIO
│       ├── pmu.rs     # I2C and PMU: supply rails, backlight, hold switch, battery
│       ├── battery.rs # Battery voltage to charge level
│       ├── lcd.rs     # LCD controller
│       ├── panel.rs   # Init sequences for the five known LCD panels
│       ├── wheel.rs   # Click wheel driver and packet decoding
│       ├── canvas.rs  # Drawing into the screen image
│       ├── font.rs    # Generated by tools/font.py
│       ├── ui.rs      # Menus and pages (no hardware access, also builds on a PC)
│       ├── flash.rs  # Pages of the internal memory, on top of whimory/
│       ├── nor.rs    # Boot chip: signs and installs a system
│       ├── nap.rs    # Stops the processor until a timer rings
│       ├── history.rs # Battery log
│       ├── saved.rs  # Settings and saves, in files with two copies
│       ├── inflate.c # Unpacks the system at boot
│       ├── format.rs # Erases everything (only in FORMAT=1 builds)
│       ├── update.rs # Reads and checks Sistema.n3g
│       ├── fat.rs     # FAT32 (also builds on a PC)
│       ├── songs.rs   # Song list from the labels of the MP3 files (also builds on a PC)
│       ├── storage.rs # Memory, FAT32 and songs together
│       ├── audio.rs   # Headphones: I2S, DMA and WM1870 codec
│       ├── usb.rs     # USB controller and what every device answers
│       ├── disk.rs    # The USB disk: SCSI (also builds on a PC)
│       ├── port.rs    # Runs programs from the disk
│       ├── buzzer.rs  # Music through the buzzer, with a fast interrupt
│       ├── mp3.rs     # Binding to libmad
│       └── player.rs  # Plays a file
├── tools/font.py      # Draws a TrueType font into font.rs, with soft edges
├── tools/battery.py  # Shows BATERIA.N3G
├── tools/pack.py     # Makes Sistema.n3g
├── tools/squeeze.py  # Compresses the system
├── tools/dex2c/       # Android game to C, for the ports
├── tools/port/        # Makes a port, and runs it on a PC
├── backup/          # Apple's original firmware 1.1.3 (not in git)
└── research/        # Third-party sources (not in git; setup.sh fetches wInd3x)
    ├── wInd3x/      # wInd3x exploit tool source
    └── rockbox/     # Rockbox source (LCD driver reference)
```

## Kernel Source

Hardware setup follows Rockbox (GPLv2 or later). Things that matter:

- wInd3x always enters at offset 0, so `_start` must be first (`linker.ld` checks it).
- The PMU is on I2C bus 0 (`0x3C600000`). Its supply rails are set before using the LCD.
- GPIO ports are `0x20` bytes apart.
- The panel needs time after power-up and a software reset (`0x01`). Without them it once
  stayed white. Toggling Hold initialises it again.
- The bootrom leaves the processor at 108 MHz. `boot.s` changes it to 216 MHz (HCLK 108,
  PCLK 54), as Rockbox does; the memory and click wheel settings are meant for that.
- The wheel is polled while drawing too, and asked for its buttons when quiet. Before
  that, `<<` was missed.
- On the test unit pressing `>>` reports SELECT, never its own bit (seen in a recording of
  the raw packets; the reason is unknown). `RightFix` in `wheel.rs` tells them apart by the
  finger position: 0 = MENU, 24 = `>>`, 48 = PLAY, 72 = `<<`. Pressing the centre while
  touching the right side therefore counts as `>>`.
- The image is loaded in the internal memory (IRAM) and moves to the 32 MB of external
  memory (SDRAM), which is cached. The memory map is in `linker.ld`. IRAM is not cached: the
  NAND and DMA controllers write there. Sound goes through a buffer of 512 KB, 3 seconds,
  seen without cache.
- The position of the DMA controller cannot be trusted while it changes of block. Believing
  it made the music go back or lose seconds, more often the more it was asked. `audio.rs`
  compares each answer with the clock and ignores those that do not agree.
- Internal memory: only the 4 GB unit with four Hynix `A514D3AD` chips is supported; any
  other one gives an error. The driver and the translation layer are Rockbox's, in C
  (`kernel/whimory/`). If the disk was not closed cleanly (usual after a forced reset), mounting
  it repairs the tables, and that writes, except in builds without `WRITE=1`.
- Error numbers: 3 = out of range, 4 = not found, 20 = `Sistema.n3g` is damaged, 29 = build that
  cannot write, 31 to 35 = `nor::Fault`, 50 = no answer from the sound chip, 51 = not an MP3,
  100 or more = disk not understood, 1000 or more = the memory cannot be mounted, 2000 or more =
  error of the translation layer; a very big one is the ID of an unknown chip.
- The battery is read every 5 seconds: green, red at 20% or less, a bolt while charging,
  empty if it cannot be read.

If something fails, the backlight flashes in groups: 2 = LCD not answering, 3 = unknown
panel, 4 = panel init failed, 5 = drawing failed, 6 = Rust panic, 7 = the
tables of the internal memory could not be written.

## USB disk

With the cable in a computer, the iPod shows up as a USB disk (mass storage, SCSI, bulk-only) in
Linux (macOS and Windows should work too, but have not been tried), with no drivers. Builds
without `WRITE=1` say that the disk is protected. The computer sees only the FAT32 partition. `kernel/src/usb.rs` drives the DesignWare controller and `disk.rs` is the disk;
it goes away while a port runs. It uses the test ID 1209:0001 of pid.codes.

The bootrom refuses images of more than 128 KB (`unexpected idle, err: 3`); `tools/squeeze.py` checks it.

## Ports

The menu **Ports** runs programs that are not part of the system: files `*.port` in the folder
`Ports` of the iPod's disk (copied from a computer). Each one
is loaded to `0x08400000`, checked (CRC-32), copied to `0x08C00000` and started with a table of
functions for the screen, the wheel, the sound and the time (`kernel/src/port.rs`,
`tools/port/port.h`). It has 15 MB of memory for itself.

`tools/dex2c` turns an old Android game (Dalvik code) into C, with a small version of what it
needs from Java and Android. `draky.c` is the main loop and the wheel controls of the first one,
*Draky and the Twilight Castle*. **The game is not here**: nothing of it can be published, and
you need your own copy of its APK.

- `build-draky.sh GAME.apk FONT.ttf NEW_FOLDER` does it all, from the APK to `draky.port`. Copy
  that file to the folder `Ports` of the iPod.
- `dex2c.py` translates, `pack.py` packs pictures, sounds, texts and letters.
- `host.c` runs the result on a PC with a script in place of the wheel, and saves screens.
- `port.ld`, `port.c`, `blob.py` make the `.port`; `emulate.c` runs it as it is in `qemu-arm`.

Controls: the finger on the wheel walks in that direction, the centre button changes of
character, MENU or PLAY pause, MENU for 3 seconds leaves. In menus, turn and press. Saved games
go to `Ports/NAME.SAV`. The game works on hardware.

## Build

```bash
./build.sh
```

Produces `kernel/hello.dfu` — a wInd3x-compatible DFU image loadable at 0x22000000.

## Detection

```bash
./detect.sh
```

Looks for `05ac:1262` (disk mode) or `05ac:1223` (DFU mode).

## Booting on Hardware (requires physical iPod)

1. Put the iPod into DFU mode:
   - Connect via USB.
   - Hold **Menu + Select** (center clickwheel) until the device reboots.
   - Keep holding until the screen blanks, shows the Apple logo, then blanks again.
   - Verify with `./detect.sh` — should show `05ac:1223` (DFU mode).

2. Load and execute the kernel:
   ```bash
   ./boot.sh
   ```

3. The screen should display:
   ```
   the main menu, with the battery icon at the top right
   ```

4. To go back to the original firmware, hold Menu+Select until it restarts and let go at the
   Apple logo. The program only lives in RAM. `backup/` is only needed if NAND is ever written.

## Safety

- `./build.sh` makes a system that **cannot write** to the internal memory nor to the boot
  chip. `WRITE=1 ./build.sh` makes one that can. Mounting a memory that was not closed
  properly also writes, so the lock is in the driver itself.
- From the computer only the FAT32 partition can be written, never Apple's.
- Installing changes 128 KB of the boot chip (`0x8000` to `0x28000`), after checking that the
  signature of what is there can be worked out. The rest has data unique to each iPod and is
  never written. **Make a copy of the whole chip first** (`wInd3x nor read 0 0 0x100000`).
- `tools/pack.py slot` makes a `Sistema.n3g` that puts back what was in the chip.
- If the power goes off while installing, the iPod has no system: DFU mode is in the
  processor and always works, so one can be loaded through USB and installed again.
- wInd3x only changes RAM.

## References

- wInd3x: https://github.com/freemyipod/wInd3x
- Rockbox iPod Nano 3G port: https://www.rockbox.org/wiki/IpodNano3GPort
- Rockbox source: https://github.com/Rockbox/rockbox
- FreeMyiPod hardware wiki: https://freemyipod.org/wiki/Hardware
- Nano 3G research: https://github.com/borocode/nano3g-rockbox-research

## License

GPL-2.0-or-later (see `LICENSE`). The LCD panel sequences and hardware setup are derived
from Rockbox: `lcd-nano3g.c` is (C) 2017 Cástor Muñoz, and `nand-nano3g.c` and
`ftl-nano3g.c` are (C) 2009 Michael Sparmann and (C) 2026 Andrew Rice. libmad is
(C) 2000-2004 Underbit Technologies, Inc., with the changes made by Rockbox. The font is
drawn from Liberation Sans, under the SIL Open Font License (see `font.rs`).

Apple's firmware is not included. It can be downloaded from Apple:
<http://appldnld.apple.com/iPod/SBML/osx/bundles/061-5164.20080722.hnt3A/iPod_26.1.1.3.ipsw>
