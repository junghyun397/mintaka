use rusty_renju::pattern::{Pattern, ThreatKind};

pub const SUPPORT_COUNT_SIZE: usize = 4;
const MAX_SUPPORT_COUNT: u32 = SUPPORT_COUNT_SIZE as u32 - 1;
const SUPPORT_LUT_SIZE: usize = SUPPORT_COUNT_SIZE * SUPPORT_COUNT_SIZE * SUPPORT_COUNT_SIZE;
pub const SCORE_LUT_SIZE: usize = ThreatKind::ALL.len() * SUPPORT_LUT_SIZE;

pub fn pattern_key(pattern: Pattern) -> usize {
    if pattern.is_empty() {
        return 0;
    }

    let threat = pattern.threat();
    let close_threes = pattern.count_close_three().min(MAX_SUPPORT_COUNT) as usize;
    let potential_fours = pattern.count_potential_four().min(MAX_SUPPORT_COUNT) as usize;
    let potential_threes = pattern.count_potential_three().min(MAX_SUPPORT_COUNT) as usize;

    score_key(threat, close_threes, potential_fours, potential_threes)
}

pub const fn score_key(threat: ThreatKind, close_threes: usize, potential_fours: usize, potential_threes: usize) -> usize {
    ((threat as usize
        * SUPPORT_COUNT_SIZE + close_threes)
            * SUPPORT_COUNT_SIZE + potential_fours)
                * SUPPORT_COUNT_SIZE + potential_threes
}
