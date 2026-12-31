//! LCD controller and panel.

use crate::canvas::{PIXELS, WIDTH};
use crate::hw::*;
use crate::panel;
use crate::ui::Rect;

const LCD: u32 = 0x3830_0000;
const LCD_WCMD: u32 = LCD + 0x04;
const LCD_WDATA: u32 = LCD + 0x40;
const LCD_STATUS: u32 = LCD + 0x1C;
const MODE_CMD: u32 = 0x8000_0C20;
const MODE_RGB565: u32 = 0x8110_0DB8;

fn lcd_mode(mode: u32) -> Result {
    wait(|| rd(LCD_STATUS) & 0x2 != 0)?;
    delay_us(1);
    wr(LCD, mode);
    Ok(())
}
fn lcd_wr(reg: u32, val: u32) -> Result {
    wait(|| rd(LCD_STATUS) & 0x10 == 0)?;
    wr(reg, val);
    Ok(())
}
fn lcd_cmd(cmd: u8, data: &[u8]) -> Result {
    lcd_wr(LCD_WCMD, cmd as u32)?;
    data.iter().try_for_each(|&d| lcd_wr(LCD_WDATA, d as u32))
}

fn lcd_read_id() -> Result<[u8; 4]> {
    lcd_mode(MODE_CMD)?;
    lcd_cmd(0x04, &[])?;
    let mut id = [0; 4];
    for byte in &mut id {
        wait(|| rd(LCD_STATUS) & 0x2 != 0)?;
        wr(LCD + 0x10, 0);
        wait(|| rd(LCD_STATUS) & 0x1 != 0)?;
        *byte = (rd(LCD + 0x14) >> 1) as u8;
    }
    Ok(id)
}

/// Brings the panel up. The error is the number of flashes to report.
pub fn init() -> core::result::Result<(), u32> {
    clock_on();
    wr(LCD + 0x20, 0x33); // bus phase timing
    // Start from a known state, whatever ran before us: DCS software reset.
    lcd_mode(MODE_CMD).map_err(|_| 2u32)?;
    lcd_cmd(0x01, &[]).map_err(|_| 2u32)?;
    delay_ms(150);
    let id = lcd_read_id().map_err(|_| 2u32)?;
    let mut steps = panel::init_for(id).ok_or(3u32)?;
    while let [cmd, n, rest @ ..] = steps {
        steps = rest;
        if *cmd == 0 {
            delay_ms(*n as u32 * 10);
        } else if let Some((data, rest)) = rest.split_at_checked(*n as usize) {
            lcd_cmd(*cmd, data).map_err(|_| 4u32)?;
            steps = rest;
        }
    }
    Ok(())
}

/// The clock of the controller, not that of the panel.
const GATE: u32 = 1 << 1; // in PWRCON0

fn clock_on() {
    wr(PWRCON0, rd(PWRCON0) & !GATE);
    delay_us(10);
}

/// Panel off. Nothing can be drawn until wake() or init().
pub fn sleep() -> Result {
    clock_on(); // send() stops it, and without it the panel hears nothing
    lcd_mode(MODE_CMD)?;
    lcd_cmd(0x28, &[])?;
    lcd_cmd(0x10, &[])?;
    delay_ms(120);
    wr(PWRCON0, rd(PWRCON0) | GATE);
    Ok(())
}

/// After sleep(). It keeps what it was showing.
pub fn wake() -> Result {
    clock_on();
    lcd_mode(MODE_CMD)?;
    lcd_cmd(0x11, &[])?;
    delay_ms(120);
    lcd_cmd(0x29, &[])?;
    delay_ms(10);
    Ok(())
}

/// Prepares the panel to receive the pixels of an area.
fn begin(r: Rect) -> Result {
    clock_on();
    let (x1, y1) = (r.x + r.w - 1, r.y + r.h - 1);
    let span = |a: i32, b: i32| [(a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8];
    lcd_mode(MODE_CMD)?;
    lcd_cmd(0x2A, &span(r.x, x1))?;
    lcd_cmd(0x2B, &span(r.y, y1))?;
    lcd_cmd(0x2C, &[])?;
    lcd_mode(MODE_RGB565)
}

/// Sends a whole screen while the processor does other things, as Rockbox
/// does. Channel 4 of the DMA controller; audio.rs has another one.
pub mod background {
    use super::*;

    const DMA: u32 = 0x3820_0000;
    const CHANNEL: u32 = DMA + 0x100 + 4 * 0x20;
    const COUNT: u32 = 4095; // pixels in a block, at most

    /// The image must not be in the cache. `blocks`: 20 blocks of 16 bytes,
    /// written without the cache at `blocks + offset`.
    pub fn start(image: u32, blocks: u32, offset: u32) -> Result {
        begin(crate::ui::SCREEN)?;
        wr(PWRCON0, rd(PWRCON0) & !(1 << 25));
        wr(DMA + 0x30, 1);
        wr(CHANNEL + 0x10, 0);
        let total = (PIXELS as u32).div_ceil(COUNT);
        for i in 0..total {
            let count = (PIXELS as u32 - i * COUNT).min(COUNT);
            let next = if i + 1 < total { blocks + (i + 1) * 16 } else { 0 };
            // From memory, moving on, to a fixed place, 16 bits each time.
            let control = count | 1 << 18 | 1 << 21 | 1 << 26 | 7 << 28;
            for (j, word) in [image + 2 * i * COUNT, LCD_WDATA, next, control].into_iter().enumerate() {
                wr(blocks + offset + i * 16 + 4 * j as u32, word);
                if i == 0 {
                    wr(CHANNEL + 4 * j as u32, word);
                }
            }
        }
        // From memory to peripheral 3, the LCD controller.
        wr(CHANNEL + 0x10, 1 << 11 | 3 << 6 | 1);
        Ok(())
    }

    pub fn busy() -> bool {
        rd(CHANNEL + 0x10) & 1 != 0
    }

    pub fn stop() {
        wr(CHANNEL + 0x10, 0);
    }
}

/// Sends one area of the image to the panel.
/// `idle` runs once per row, so that input is not missed meanwhile.
pub fn send(image: &[u16; PIXELS], r: Rect, mut idle: impl FnMut()) -> Result {
    begin(r)?;
    for row in image.chunks_exact(WIDTH as usize).skip(r.y as usize).take(r.h as usize) {
        idle();
        for &pixel in row.iter().skip(r.x as usize).take(r.w as usize) {
            lcd_wr(LCD_WDATA, pixel as u32)?;
        }
    }
    // The panel shows it on its own: the controller is not needed.
    wait(|| rd(LCD_STATUS) & 0x2 != 0)?;
    delay_us(1);
    wr(PWRCON0, rd(PWRCON0) | GATE);
    Ok(())
}
