use crate::eval::pattern_encode;
use rusty_renju::board::Board;
use rusty_renju::const_for;
use rusty_renju::notation::color::{Color, ColorContainer};
use rusty_renju::notation::pos::{self, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::pattern::ThreatKind;
use crate::search_endgame::EndgameSearchKind;

const FORBIDDEN_ORDERING_SCORE: i16 = -1024;
const EDGE_MARGIN: u8 = 3;
const EDGE_PENALTY: i16 = 40;

pub fn score_endgame<const R: RuleKind, const E: EndgameSearchKind>(board: &Board<R>, pos: Pos) -> i16 {
    let keys = ColorContainer::new(
        pattern_encode::pattern_key(board.patterns.field[Color::Black][pos.idx_usize()]),
        pattern_encode::pattern_key(board.patterns.field[Color::White][pos.idx_usize()]),
    );

    let penalty = EDGE_PENALTY * EDGE_MARGIN.saturating_sub(pos::CENTER_ROW_COL - pos::CENTER.distance(pos)) as i16;

    let attack_lut = match E {
        EndgameSearchKind::VCF => VCF_ATTACK_LUT,
        _ => ATTACK_LUT,
    };

    attack_lut[keys[board.player]] + DEFENSE_LUT[keys[!board.player]] - penalty
}

pub fn score<const R: RuleKind>(board: &Board<R>, pos: Pos) -> i16 {
    let mut keys = ColorContainer::new(
        pattern_encode::pattern_key(board.patterns.field[Color::Black][pos.idx_usize()]),
        pattern_encode::pattern_key(board.patterns.field[Color::White][pos.idx_usize()]),
    );

    if board.patterns.is_forbidden(pos) {
        if board.player == Color::Black {
            return FORBIDDEN_ORDERING_SCORE;
        }

        keys[Color::Black] = 0;
    }

    let penalty = EDGE_PENALTY * EDGE_MARGIN.saturating_sub(pos::CENTER_ROW_COL - pos::CENTER.distance(pos)) as i16;

    ATTACK_LUT[keys[board.player]] + DEFENSE_LUT[keys[!board.player]] - penalty
}

struct OrderingWeights {
    open_three: i16,
    double_three: i16,
    closed_four: i16,
    three_four: i16,
    fork_four: i16,
    five: i16,
    potential_four: i16,
    potential_three: i16,
}

const ATTACK_WEIGHTS: OrderingWeights = OrderingWeights {
    open_three: 264,
    double_three: 400,
    closed_four: 240,
    three_four: 676,
    fork_four: 2000,
    five: 4000,
    potential_four: 112,
    potential_three: 96,
};

const VCF_ATTACK_WEIGHTS: OrderingWeights = OrderingWeights {
    potential_four: 368,
    potential_three: 256,
    ..ATTACK_WEIGHTS
};

const DEFENSE_WEIGHTS: OrderingWeights = OrderingWeights {
    open_three: 176,
    double_three: 288,
    closed_four: 208,
    three_four: 700,
    fork_four: 484,
    five: 2400,
    potential_four: 64,
    potential_three: 40,
};

static ATTACK_LUT: [i16; pattern_encode::SCORE_LUT_SIZE] = build_ordering_lut(ATTACK_WEIGHTS);
static VCF_ATTACK_LUT: [i16; pattern_encode::SCORE_LUT_SIZE] = build_ordering_lut(VCF_ATTACK_WEIGHTS);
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

                    lut[key] = forcing
                        + weights.potential_four * potential_fours as i16
                        + weights.potential_three * potential_threes as i16;
                });
            });
        });
    });

    lut
}
