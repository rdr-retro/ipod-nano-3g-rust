//! From battery voltage to charge level.

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

/// Millivolts at 0%, 10%, ... 100%, from Rockbox.
static DISCHARGE: [u16; 11] = [3500, 3670, 3720, 3750, 3770, 3800, 3860, 3920, 3980, 4070, 4170];
static CHARGE: [u16; 11] = [3700, 3820, 3900, 3950, 3990, 4030, 4070, 4120, 4170, 4190, 4200];

pub fn percent(mv: u32, charging: bool) -> u8 {
    let curve = if charging { &CHARGE } else { &DISCHARGE };
    let mut previous = curve[0] as u32;
    if mv <= previous {
        return 0;
    }
    for (i, &next) in curve.iter().enumerate().skip(1) {
        let next = next as u32;
        if mv < next {
            return (10 * (i as u32 - 1) + 10 * (mv - previous) / (next - previous)) as u8;
        }
        previous = next;
    }
    100
}
