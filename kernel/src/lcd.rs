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

/// Sends one area of the image to the panel.
/// `idle` runs once per row, so that input is not missed meanwhile.
pub fn send(image: &[u16; PIXELS], r: Rect, mut idle: impl FnMut()) -> Result {
    let (x1, y1) = (r.x + r.w - 1, r.y + r.h - 1);
    let span = |a: i32, b: i32| [(a >> 8) as u8, a as u8, (b >> 8) as u8, b as u8];
    lcd_mode(MODE_CMD)?;
    lcd_cmd(0x2A, &span(r.x, x1))?;
    lcd_cmd(0x2B, &span(r.y, y1))?;
    lcd_cmd(0x2C, &[])?;
    lcd_mode(MODE_RGB565)?;
    for row in image.chunks_exact(WIDTH as usize).skip(r.y as usize).take(r.h as usize) {
        idle();
        for &pixel in row.iter().skip(r.x as usize).take(r.w as usize) {
            lcd_wr(LCD_WDATA, pixel as u32)?;
        }
    }
    Ok(())
}
