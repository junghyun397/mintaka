use crate::eval::pattern_encode;
use rusty_renju::board::Board;
use rusty_renju::const_for;
use rusty_renju::notation::color::{Color, ColorContainer};
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::pattern::ThreatKind;

const FORBIDDEN_ORDERING_SCORE: i16 = -1024;
const MAX_ORDERING_SCORE: i32 = 30000;

pub fn score<const R: RuleKind>(board: &Board<R>, pos: Pos) -> i16 {
    let mut keys = ColorContainer::new(
        pattern_encode::pattern_key(board.patterns.field[Color::Black][pos.idx_usize()]),
        pattern_encode::pattern_key(board.patterns.field[Color::White][pos.idx_usize()]),
    );

    if board.patterns.is_forbidden(pos) {
        if board.player_color == Color::Black {
            return FORBIDDEN_ORDERING_SCORE;
        }

        keys[Color::Black] = 0;
    }

    (ATTACK_LUT[keys[board.player_color]] as i32 + DEFENSE_LUT[keys[!board.player_color]] as i32)
        .min(MAX_ORDERING_SCORE) as i16
}

struct OrderingWeights {
    closed_four: i16,
    open_three: i16,
    double_three: i16,
    three_four: i16,
    fork_four: i16,
    five: i16,
    close_three: i16,
    potential_four: i16,
    potential_three: i16,
    close_three_potential_four: i16,
    support_potential_three: i16,
    close_three_pairs: i16,
    potential_four_pairs: i16,
    potential_three_pairs: i16,
}

const ATTACK_WEIGHTS: OrderingWeights = OrderingWeights {
    closed_four: 203,
    open_three: 270,
    double_three: 519,
    three_four: 676,
    fork_four: 2000,
    five: 4000,
    close_three: 0,
    potential_four: 115,
    potential_three: 104,
    close_three_potential_four: 0,
    support_potential_three: 0,
    close_three_pairs: 17,
    potential_four_pairs: 6,
    potential_three_pairs: 0,
};

const DEFENSE_WEIGHTS: OrderingWeights = OrderingWeights {
    closed_four: 192,
    open_three: 124,
    double_three: 149,
    three_four: 700,
    fork_four: 484,
    five: 2400,
    close_three: 0,
    potential_four: 47,
    potential_three: 22,
    close_three_potential_four: 10,
    support_potential_three: 0,
    close_three_pairs: 10,
    potential_four_pairs: 4,
    potential_three_pairs: 0,
};

static ATTACK_LUT: [i16; pattern_encode::SCORE_LUT_SIZE] = build_ordering_lut(ATTACK_WEIGHTS);
static DEFENSE_LUT: [i16; pattern_encode::SCORE_LUT_SIZE] = build_ordering_lut(DEFENSE_WEIGHTS);

const fn build_ordering_lut(weights: OrderingWeights) -> [i16; pattern_encode::SCORE_LUT_SIZE] {
    let mut lut = [0; pattern_encode::SCORE_LUT_SIZE];

    const_for!(threat_idx in 0, ThreatKind::ALL.len(); {
        let threat = ThreatKind::ALL[threat_idx];
        let forcing = match threat {
            ThreatKind::Quiet => 0,
            ThreatKind::OpenThree => weights.open_three,
            ThreatKind::DoubleThree => weights.double_three,
            ThreatKind::ClosedFour => weights.closed_four,
            ThreatKind::ThreeFour => weights.three_four,
            ThreatKind::ForkFour => weights.fork_four,
            ThreatKind::Five => weights.five,
        };

        const_for!(close_threes in 0, pattern_encode::SUPPORT_COUNT_SIZE; {
            const_for!(potential_fours in 0, pattern_encode::SUPPORT_COUNT_SIZE; {
                const_for!(potential_threes in 0, pattern_encode::SUPPORT_COUNT_SIZE; {
                    let key = pattern_encode::score_key(threat, close_threes, potential_fours, potential_threes);

                    let close_threes = close_threes as i16;
                    let potential_fours = potential_fours as i16;
                    let potential_threes = potential_threes as i16;

                    lut[key] = forcing
                        + weights.close_three * close_threes
                        + weights.potential_four * potential_fours
                        + weights.potential_three * potential_threes
                        + weights.close_three_potential_four * close_threes * potential_fours
                        + weights.support_potential_three * (close_threes + potential_fours) * potential_threes
                        + weights.close_three_pairs * close_threes * (close_threes - 1)
                        + weights.potential_four_pairs * potential_fours * (potential_fours - 1)
                        + weights.potential_three_pairs * potential_threes * (potential_threes - 1);
                });
            });
        });
    });

    lut
}
