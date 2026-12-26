use rusty_renju::notation::direction::Direction;
use rusty_renju::pattern::{self, Pattern, ThreatKind};
use rusty_renju::{const_for, const_min};

pub const SUPPORT_COUNT_SIZE: usize = 4;
const SUPPORT_LUT_SIZE: usize = SUPPORT_COUNT_SIZE * SUPPORT_COUNT_SIZE * SUPPORT_COUNT_SIZE;
pub const SCORE_LUT_SIZE: usize = ThreatKind::ALL.len() * SUPPORT_LUT_SIZE;

const RADIX: usize = Direction::ALL.len() + 1;
const FIVE_WEIGHT: usize = (2 * Direction::ALL.len() + 1) * RADIX;

pub const fn shade_potential_four(unit: u8) -> u8 {
    if unit == pattern::POTENTIAL_FOUR {
        unit
    } else {
        unit & !pattern::POTENTIAL_FOUR
    }
}

pub fn pattern_key(pattern: Pattern) -> usize {
    if pattern.is_empty() {
        return 0;
    }

    let [support, threat] = Direction::ALL.into_iter()
        .map(|direction| DIRECTION_LUT[pattern[direction] as usize])
        .sum::<u16>()
        .to_le_bytes();

    THREAT_KEYS[threat as usize] as usize + SUPPORT_KEYS[support as usize] as usize
}

pub const fn score_key(threat: ThreatKind, close_threes: usize, potential_fours: usize, potential_threes: usize) -> usize {
    ((threat as usize
        * SUPPORT_COUNT_SIZE + close_threes)
        * SUPPORT_COUNT_SIZE + potential_fours)
        * SUPPORT_COUNT_SIZE + potential_threes
}

const DIRECTION_LUT: [u16; 256] = {
    let mut lut = [0; 256];

    const_for!(idx in 0, lut.len(); {
        let unit = shade_potential_four(idx as u8);
        let close_three = (unit & pattern::CLOSE_THREE != 0) as usize;
        let potential_four = (unit & pattern::POTENTIAL_FOUR != 0) as usize;
        let potential_three = (unit & pattern::POTENTIAL_THREE != 0) as usize;
        let support = (close_three * RADIX + potential_four) * RADIX + potential_three;

        let threat = if unit & pattern::FIVE != 0 {
            FIVE_WEIGHT
        } else if unit & pattern::OPEN_FOUR != 0 {
            2 * RADIX
        } else {
            let closed_fours = (unit & pattern::CLOSED_FOURS).count_ones() as usize;
            let open_three = (unit & pattern::OPEN_THREE != 0) as usize;
            closed_fours * RADIX + open_three
        };

        lut[idx] = u16::from_le_bytes([support as u8, threat as u8]);
    });

    lut
};

const SUPPORT_KEYS: [u8; 256] = {
    let mut keys = [0; 256];

    const_for!(sum in 0, 256; {
        let close_threes = const_min!(sum / (RADIX * RADIX), SUPPORT_COUNT_SIZE - 1);
        let potential_fours = const_min!(sum / RADIX % RADIX, SUPPORT_COUNT_SIZE - 1);
        let potential_threes = const_min!(sum % RADIX, SUPPORT_COUNT_SIZE - 1);

        keys[sum] = score_key(ThreatKind::Quiet, close_threes, potential_fours, potential_threes) as u8;
    });

    keys
};

const THREAT_KEYS: [u16; 256] = {
    let mut keys = [0; 256];

    const_for!(sum in 0, 256; {
        let fours = (sum / RADIX) as u32;
        let open_threes = (sum % RADIX) as u32;
        let threat = ThreatKind::from_counts(sum >= FIVE_WEIGHT, false, fours, open_threes);

        keys[sum] = score_key(threat, 0, 0, 0) as u16;
    });

    keys
};
