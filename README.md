# iPod Nano 3G (MB245/A1236) Bare-Metal Rust Firmware

- Phase 1: Hello World on the physical screen. Working on hardware (commit `99da25b`).
- Phase 2: click wheel, five buttons and hold switch. Working on hardware (commit `4cb0a12`).
- Phase 3: tiny operating system, about 5.5 KB. So far a top bar with a battery icon, which
  shows on hardware. The accuracy of the level and the charging bolt are not checked yet.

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
│   ├── linker.ld
│   └── src/
│       ├── main.rs  # Startup and main loop
│       ├── hw.rs    # Register access, clocks, timer, GPIO
│       ├── pmu.rs   # I2C and PMU: supply rails, backlight, hold switch
│       ├── lcd.rs   # LCD controller, partial redraws
│       ├── panel.rs # Init sequences for the five known LCD panels
│       ├── battery.rs # Battery voltage to charge level
│       ├── wheel.rs # Click wheel driver and packet decoding (not used by the desktop yet)
│       ├── ui.rs    # Desktop drawing (no hardware access, also builds on a PC)
│       └── font.rs  # 5x7 font: capitals and digits (not used by the desktop yet)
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
- The stack top is `0x22020000`. There is no `.bss` zeroing, so `linker.ld` rejects a `.bss`.

- The panel needs time after power-up and a software reset (`0x01`). Without them it once
  stayed white. Toggling Hold initialises it again.
- The bootrom leaves PCLK at 27 MHz. We raise it to 54 MHz, the speed Rockbox uses with
  the same click wheel settings.
- The wheel is polled while drawing too, and asked for its buttons when quiet. Before
  that, `<<` was missed.
- On the test unit pressing `>>` reports SELECT, never its own bit (seen in a recording of
  the raw packets; the reason is unknown). `RightFix` in `wheel.rs` tells them apart by the
  finger position: 0 = MENU, 24 = `>>`, 48 = PLAY, 72 = `<<`. Pressing the centre while
  touching the right side therefore counts as `>>`.
- There is no framebuffer (it would take 150 KB): `ui::pixel` computes each pixel while
  drawing, and only the areas that change are redrawn.
- The battery is read every 5 seconds: green, red at 20% or less, a bolt while charging,
  empty if it cannot be read.

If something fails, the backlight flashes in groups: 2 = LCD not answering, 3 = unknown
panel, 4 = panel init failed, 5 = drawing failed, 6 = Rust panic.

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
   a top bar with the battery icon on the right
   ```

4. To go back to the original firmware, hold Menu+Select until it restarts and let go at the
   Apple logo. The program only lives in RAM. `backup/` is only needed if NAND is ever written.

## Safety

- Code runs **exclusively from IRAM (0x22000000)**.
- **NAND is never written.**
- **Original firmware is never overwritten.**
- **Bootloader is never modified.**
- **No partitions are erased.**
- **No calibration data is altered.**
- The wInd3x exploit is **temporary** — a reboot restores the original OS.

## References

- wInd3x: https://github.com/freemyipod/wInd3x
- Rockbox iPod Nano 3G port: https://www.rockbox.org/wiki/IpodNano3GPort
- Rockbox source: https://github.com/Rockbox/rockbox
- FreeMyiPod hardware wiki: https://freemyipod.org/wiki/Hardware
- Nano 3G research: https://github.com/borocode/nano3g-rockbox-research

## License

GPL-2.0-or-later (see `LICENSE`). The LCD panel sequences and hardware setup are derived
from Rockbox; `lcd-nano3g.c` is (C) 2017 Cástor Muñoz.

Apple's firmware is not included. It can be downloaded from Apple:
<http://appldnld.apple.com/iPod/SBML/osx/bundles/061-5164.20080722.hnt3A/iPod_26.1.1.3.ipsw>
