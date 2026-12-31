//! PMU (Dialog D1671) on I2C bus 0: supply rails, backlight, hold switch,
//! battery.

use crate::battery::{self, Battery};
use crate::hw::*;

const IIC: u32 = 0x3C60_0000;
const IICCON: u32 = IIC;
const IICSTAT: u32 = IIC + 0x04;
const IICDS: u32 = IIC + 0x0C;
const IICSTA2: u32 = IIC + 0x20;
const PMU: u8 = 0xE6;
const PMU_LEDCTL: u8 = 0x20;

/// Answers take microseconds. Waiting longer would leave the music without
/// sound to play.
fn iic_wait(cond: impl Fn() -> bool) -> Result {
    let start = now_us();
    while !cond() {
        if now_us().wrapping_sub(start) > 2000 {
            return Err(Timeout);
        }
    }
    Ok(())
}

/// Every I2C register write has to wait for the previous one to settle.
fn iic_ready() -> Result {
    iic_wait(|| rd(IIC + 0x10) == 0)
}
fn iic_wr(reg: u32, val: u32) -> Result {
    iic_ready()?;
    wr(reg, val);
    Ok(())
}
fn iic_wait_io() -> Result {
    const DONE: u32 = 1 << 8 | 1 << 13;
    iic_ready()?;
    iic_wait(|| rd(IICSTAT) & 1 << 5 == 0 || rd(IICSTA2) & DONE != 0)?;
    wr(IICSTA2, rd(IICSTA2) | DONE);
    Ok(())
}
fn iic_wait_ack() -> Result {
    iic_wait_io()?;
    if rd(IICSTAT) & 1 == 0 { Ok(()) } else { Err(Timeout) }
}

fn iic_init() -> Result {
    iic_wr(IIC + 0x08, 0x40)?;
    iic_wr(IIC + 0x14, 1)?; // source clock = ECLK
    iic_wr(IIC + 0x18, 0)?;
    iic_wr(IICSTAT, 0x80)?;
    iic_wr(IICCON, 0)?;
    iic_wr(IICSTA2, 0x3F00)?;
    iic_ready()
}
fn iic_start(slave: u8, read: bool) -> Result {
    let mode = if read { 0x80 } else { 0xC0 };
    iic_wr(IICCON, 1 << 7)?;
    iic_wr(IICSTAT, mode)?;
    iic_wr(IICDS, (slave | read as u8) as u32)?;
    iic_wr(IICSTAT, mode | 0x30)?;
    iic_wait_ack()
}
fn iic_send(byte: u8) -> Result {
    iic_wr(IICDS, byte as u32)?;
    delay_us(5);
    iic_ready()?;
    wr(IICCON, rd(IICCON));
    iic_wait_ack()
}
fn iic_stop() -> Result {
    iic_ready()?;
    wr(IICSTAT, rd(IICSTAT) & !0x20);
    iic_wr(IICCON, 0x10)?;
    iic_wait_io()
}

fn pmu_write(reg: u8, val: u8) -> Result {
    write_to(PMU, reg, val)
}
/// Sends two bytes to any chip of the bus.
pub fn write_to(slave: u8, reg: u8, val: u8) -> Result {
    let sent = iic_start(slave, false)
        .and_then(|_| iic_send(reg))
        .and_then(|_| iic_send(val));
    iic_stop()?;
    sent
}
fn pmu_read(reg: u8) -> Result<u8> {
    let sent = iic_start(PMU, false).and_then(|_| iic_send(reg));
    iic_stop()?;
    sent?;
    let val = iic_start(PMU, true).and_then(|_| {
        iic_ready()?;
        wr(IICCON, rd(IICCON) & !0x80); // NAK: single byte
        iic_wait_io()?;
        Ok(rd(IICDS) as u8)
    });
    iic_stop()?;
    val
}

/// Supply rails, with the values Rockbox's bootloader uses.
pub fn init() -> Result {
    iic_init()?;
    pmu_write(0x1B, 0x14)?;
    pmu_write(0x16, 0x14)?;
    pmu_write(0x15, 0x14)?;
    pmu_write(0x18, 0x18)?;
    pmu_write(0x10, pmu_read(0x10)? & 0xDF | 0x08)?;
    allow_500_ma(false)
}

/// What can be taken from the USB cable: 100 mA, or 500 once the computer
/// has agreed, or from a charger. With 100 there is hardly anything left for the battery.
pub fn allow_500_ma(on: bool) -> Result {
    pmu_write(0x21, pmu_read(0x21)? & !1 | on as u8)
}

/// How the charger is, in a line: inputs, state, control and charger (the
/// registers 04, 05, 08 and 21), and the battery.
pub fn charger_report() -> [u8; 16] {
    let mut line = *b"???????? 0000mV ";
    for (i, reg) in [0x04, 0x05, 0x08, 0x21].into_iter().enumerate() {
        if let Ok(value) = pmu_read(reg) {
            line[2 * i] = b"0123456789ABCDEF"[value as usize >> 4];
            line[2 * i + 1] = b"0123456789ABCDEF"[value as usize & 15];
        }
    }
    let mut mv = battery_mv().unwrap_or(0);
    for digit in line[9..13].iter_mut().rev() {
        *digit = b'0' + (mv % 10) as u8;
        mv /= 10;
    }
    line
}
/// Backlight level, 1 to 31. 0 turns it off.
pub fn backlight(level: u8) {
    // bit 7 = enable, bit 6 = set by Apple's firmware, bits 0..4 = level
    let _ = pmu_write(PMU_LEDCTL, if level > 0 { 0xC0 | level & 0x1F } else { 0x40 });
}

/// Hold switch: bit 0 of STATUSB is 0 while locked.
pub fn hold() -> Result<bool> {
    Ok(pmu_read(0x05)? & 1 == 0)
}

/// Battery voltage in millivolts (conversion measured by Rockbox).
pub fn battery_mv() -> Result<u32> {
    const ADCCTL: u8 = 0x30;
    const START: u8 = 0x08;
    let mut sum = 0;
    for _ in 0..4 {
        pmu_write(ADCCTL, 0x24 | START)?; // 0x24 = battery input
        for _ in 0..20 {
            delay_us(50);
            if pmu_read(ADCCTL)? & START == 0 {
                break;
            }
        }
        sum += (pmu_read(0x32)? as u32) << 2 | pmu_read(0x31)? as u32 & 3;
    }
    pmu_write(ADCCTL, 0x20)?; // idle
    Ok(2500 + sum / 4 * 2000 / 1023)
}

/// Turns everything off but the PMU itself. Returns only if it could not.
pub fn power_off() {
    const EVENTS: u8 = 0x02;
    const MASKS: u8 = 0x06;
    // What can wake it up, as Rockbox leaves it: cable and hold switch, apart
    // from the buttons. And forget what has already happened.
    for (reg, value) in [(MASKS, 0xC7), (MASKS + 1, 0xFE), (EVENTS, 0xFF), (EVENTS + 1, 0xFF), (0x08, 0x01)] {
        let _ = pmu_write(reg, value);
    }
    delay_ms(2000);
}

/// Something gives power through the USB cable.
pub fn cable() -> Result<bool> {
    Ok(pmu_read(0x04)? & 0x08 != 0)
}

/// USB power present, charger enabled, not suspended and not finished.
fn charging() -> Result<bool> {
    Ok(pmu_read(0x04)? & 0x08 != 0
        && pmu_read(0x21)? & 0x7E != 0
        && pmu_read(0x08)? & 0x04 == 0
        && pmu_read(0x05)? & 0x06 == 0)
}

pub fn battery() -> Result<Battery> {
    let charging = charging()?;
    Ok(Battery { percent: battery::percent(battery_mv()?, charging), charging })
}
