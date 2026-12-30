use crate::eval::pattern_encode;
use crate::utils::depth;
use rusty_renju::board::{Board, MoveArtifact};
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos::{self, Pos};
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::Score;
use rusty_renju::pattern::{Pattern, ThreatKind};
use rusty_renju::slice::{self, Slice, Slices};
use rusty_renju::{const_for, pattern};

const MAX_PATTERN_CHANGES: usize = pos::U_BOARD_WIDTH * Direction::ALL.len() * Color::ALL.len();
const PATTERN_SCORE_DIVISOR: i32 = 4;
const TEMPO_BONUS: i32 = 115;
const COUNTER_ATTACK_BONUS: i32 = 33;

const PATTERN_SCORE_COUNT: usize = pattern::PATTERN_SIZE * Color::ALL.len();
type PatternScores = [i16; PATTERN_SCORE_COUNT];

#[derive(Clone)]
pub struct HeuristicEvaluator<const R: RuleKind> {
    pattern_scores: PatternScores,
    states: Box<[EvalState<R>; depth::MAX_PLY_SLOTS]>,
    ply: usize,
}

impl<const R: RuleKind> HeuristicEvaluator<R> {
    pub fn new(board: &Board<R>) -> Self {
        let mut states: Box<[_; depth::MAX_PLY_SLOTS]> = vec![EvalState::EMPTY; depth::MAX_PLY_SLOTS]
            .into_boxed_slice()
            .try_into()
            .ok()
            .unwrap();

        let mut pattern_scores = [0; PATTERN_SCORE_COUNT];
        states[0].init(board, &mut pattern_scores);

        Self { pattern_scores, states, ply: 0 }
    }

    pub fn play(&mut self, board: &Board<R>, artifact: &MoveArtifact, pos: Pos) {
        let next = self.ply + 1;
        self.states[next].scores = self.states[self.ply].scores;
        self.states[next].update(board, artifact, pos, &mut self.pattern_scores);
        self.ply = next;
    }

    pub fn undo(&mut self) {
        self.states[self.ply].changes.restore(&mut self.pattern_scores);
        self.ply -= 1;
    }

    pub fn evaluate(&self, board: &Board<R>) -> Score {
        self.states[self.ply].evaluate(board, &self.pattern_scores)
    }
}

#[derive(Copy, Clone)]
struct PatternChange {
    index: u16,
    score: i16,
}

#[derive(Clone)]
struct PatternChanges {
    entries: [PatternChange; MAX_PATTERN_CHANGES],
    len: usize,
}

impl PatternChanges {
    const EMPTY: Self = Self {
        entries: [PatternChange { index: 0, score: 0 }; MAX_PATTERN_CHANGES],
        len: 0,
    };

    fn restore(&self, scores: &mut PatternScores) {
        for change in self.entries[..self.len].iter().rev() {
            scores[change.index as usize] = change.score;
        }
    }
}

#[derive(Copy, Clone)]
struct EvalScores {
    pattern_score_black: i32,
    slice_scores: SliceScores,
}

#[derive(Clone)]
struct EvalState<const R: RuleKind> {
    scores: EvalScores,
    changes: PatternChanges,
}

impl<const R: RuleKind> EvalState<R> {
    const SCORE_LUT: [[i16; pattern_encode::SCORE_LUT_SIZE]; 2] = build_score_lut::<R>();
    const EMPTY: Self = Self {
        scores: EvalScores {
            pattern_score_black: 0,
            slice_scores: SliceScores::EMPTY,
        },
        changes: PatternChanges::EMPTY,
    };

    fn init(&mut self, board: &Board<R>, pattern_scores: &mut PatternScores) {
        self.scores.slice_scores.init::<R>(&board.slices);

        for idx in 0 .. pos::BOARD_SIZE {
            let pos = Pos::from_index(idx as u8);
            for color in Color::ALL {
                pattern_scores[score_index(pos, color)] = Self::pattern_score(board.patterns.field[color][idx], color);
            }

            self.scores.pattern_score_black += pattern_scores[score_index(pos, Color::Black)] as i32
                - pattern_scores[score_index(pos, Color::White)] as i32;
        }
    }

    fn update(&mut self, board: &Board<R>, artifact: &MoveArtifact, pos: Pos, pattern_scores: &mut PatternScores) {
        self.scores.slice_scores.update::<R>(&board.slices, pos);

        let mut update = PatternUpdate {
            board,
            artifact,
            plied: pos,
            scores: pattern_scores,
            changes: self.changes.entries.iter_mut(),
        };

        self.scores.pattern_score_black += update.update_color::<{ Color::Black }>()
            - update.update_color::<{ Color::White }>();
        self.changes.len = MAX_PATTERN_CHANGES - update.changes.len();
    }

    fn evaluate(&self, board: &Board<R>, pattern_scores: &PatternScores) -> Score {
        let sign = if board.player == Color::Black { 1 } else { -1 };

        let pattern_score = sign * self.legal_pattern_score_black(board, pattern_scores) / PATTERN_SCORE_DIVISOR;
        let slice_score = sign * self.scores.slice_scores.score_black;

        let own_pressure = threat_pressure(board, board.player);
        let opponent_pressure = threat_pressure(board, !board.player);

        let pressure_score = (own_pressure * 2 - opponent_pressure) / 2;
        let counter_attack_bonus = if can_counter_attack(board) { COUNTER_ATTACK_BONUS } else { 0 };

        let score = pattern_score + slice_score + pressure_score + TEMPO_BONUS + counter_attack_bonus;
        let max_score = Score::MATE_MIN.value_i32() - 1;

        Score::from_i32(score.clamp(-max_score, max_score))
    }

    fn legal_pattern_score_black(&self, board: &Board<R>, pattern_scores: &PatternScores) -> i32 {
        let mut score = self.scores.pattern_score_black;

        if R == RuleKind::Renju {
            let forbidden_field = board.patterns.forbidden_field & !board.hot_field;

            for pos in forbidden_field.iter_hot_pos() {
                score -= pattern_scores[score_index(pos, Color::Black)] as i32;
            }
        }

        score
    }

    fn pattern_score(pattern: Pattern, color: Color) -> i16 {
        Self::SCORE_LUT[color as usize][pattern_encode::pattern_key(pattern)]
    }
}

struct PatternUpdate<'a, const R: RuleKind> {
    board: &'a Board<R>,
    artifact: &'a MoveArtifact,
    plied: Pos,
    scores: &'a mut PatternScores,
    changes: std::slice::IterMut<'a, PatternChange>,
}

impl<const R: RuleKind> PatternUpdate<'_, R> {
    #[inline(always)]
    fn update_color<const C: Color>(&mut self) -> i32 {
        self.update_direction::<C, { Direction::Horizontal }>()
            + self.update_direction::<C, { Direction::Vertical }>()
            + self.update_direction::<C, { Direction::Ascending }>()
            + self.update_direction::<C, { Direction::Descending }>()
    }

    #[inline(always)]
    fn update_direction<const C: Color, const D: Direction>(&mut self) -> i32 {
        let mut changed_bitmap = self.artifact.directions[C][D];
        let start_pos = Slices::slice_start_pos(D, self.plied);
        let mut score_delta = 0;

        while let Some(slice_idx) = changed_bitmap.lowest_one() {
            changed_bitmap &= changed_bitmap - 1;

            let pos = start_pos.directional_offset_unchecked(D, slice_idx as isize);
            let index = score_index(pos, C);
            let score = EvalState::<R>::pattern_score(self.board.patterns.field[C][pos.idx_usize()], C);
            let old_score = std::mem::replace(&mut self.scores[index], score);

            *self.changes.next().unwrap() = PatternChange { index: index as u16, score: old_score };
            score_delta += score as i32 - old_score as i32;
        }

        score_delta
    }
}

fn score_index(pos: Pos, color: Color) -> usize {
    pos.idx_usize() * Color::ALL.len() + color as usize
}

struct ThreatPressureWeights {
    open_three: i32,
    closed_four: i32,
    close_three: i32,
}

fn threat_pressure<const R: RuleKind>(board: &Board<R>, color: Color) -> i32 {
    const COUNT_WEIGHT: [i32; 5] = [0, 16, 24, 28, 30];
    const COUNT_WEIGHT_SCALE: i32 = 16;

    const ATTACK: ThreatPressureWeights = ThreatPressureWeights {
        open_three: 115,
        closed_four: 27,
        close_three: 0,
    };

    const DEFENSE: ThreatPressureWeights = ThreatPressureWeights {
        open_three: 87,
        closed_four: 0,
        close_three: 247,
    };

    let legal = board.legal_field(color);
    let indexes = &board.patterns.indexes[color];
    let open_threes = (indexes.open_threes & legal).count_hots().min(4) as usize;
    let closed_fours = (indexes.closed_fours & legal).count_hots().min(4) as usize;
    let close_threes = (indexes.close_threes & legal).count_hots().min(4) as usize;
    let weights = if color == board.player { ATTACK } else { DEFENSE };

    (weights.open_three * COUNT_WEIGHT[open_threes]
        + weights.closed_four * COUNT_WEIGHT[closed_fours]
        + weights.close_three * COUNT_WEIGHT[close_threes]) / COUNT_WEIGHT_SCALE
}

fn can_counter_attack<const R: RuleKind>(board: &Board<R>) -> bool {
    !board.patterns.effective_fork_four_field(!board.player).is_empty()
        && !(board.patterns.indexes[board.player].closed_fours & board.legal_field(board.player)).is_empty()
}

const WINDOW_LENGTH: u8 = 5;
const WINDOW_MASK: u16 = (1 << WINDOW_LENGTH) - 1;
const WINDOW_LUT_SIZE: usize = 1 << (WINDOW_LENGTH * 2);
const RENJU_BLACK_WINDOW_LENGTH: u8 = WINDOW_LENGTH + 2;
const RENJU_WINDOW_LUT_SIZE: usize = 1 << (RENJU_BLACK_WINDOW_LENGTH + WINDOW_LENGTH);

#[derive(Copy, Clone)]
struct SliceScores {
    scores: [i16; slice::TOTAL_SLICE_AMOUNT],
    score_black: i32,
}

impl SliceScores {
    const EMPTY: Self = Self {
        scores: [0; slice::TOTAL_SLICE_AMOUNT],
        score_black: 0,
    };

    fn init<const R: RuleKind>(&mut self, slices: &Slices) {
        self.init_direction::<R, { Direction::Horizontal }>(&slices.horizontal_slices);
        self.init_direction::<R, { Direction::Vertical }>(&slices.vertical_slices);
        self.init_direction::<R, { Direction::Ascending }>(&slices.ascending_slices);
        self.init_direction::<R, { Direction::Descending }>(&slices.descending_slices);
    }

    fn init_direction<const R: RuleKind, const D: Direction>(&mut self, slices: &[Slice]) {
        for slice in slices {
            self.update_slice::<R, D>(slice);
        }
    }

    fn update<const R: RuleKind>(&mut self, slices: &Slices, pos: Pos) {
        self.update_slice::<R, { Direction::Horizontal }>(&slices.horizontal_slices[pos.row_usize()]);
        self.update_slice::<R, { Direction::Vertical }>(&slices.vertical_slices[pos.col_usize()]);

        if let Some(slice) = slices.ascending_slice(pos) {
            self.update_slice::<R, { Direction::Ascending }>(slice);
        }

        if let Some(slice) = slices.descending_slice(pos) {
            self.update_slice::<R, { Direction::Descending }>(slice);
        }
    }

    fn update_slice<const R: RuleKind, const D: Direction>(&mut self, slice: &Slice) {
        let idx = Slice::slices_idx::<D>(slice.idx);

        let length = match D {
            Direction::Horizontal | Direction::Vertical => pos::BOARD_WIDTH,
            _ => slice.length.clamp(WINDOW_LENGTH, pos::BOARD_WIDTH),
        };
        let windows = length - WINDOW_LENGTH + 1;

        let score = (0 .. windows)
            .map(|start| window_value::<R>(slice, start))
            .sum::<i16>();

        let old_score = std::mem::replace(&mut self.scores[idx], score);
        self.score_black += score as i32 - old_score as i32;
    }
}

fn window_value<const R: RuleKind>(slice: &Slice, start: u8) -> i16 {
    let black = slice.stones[Color::Black];
    let white = slice.stones[Color::White];

    match R {
        RuleKind::Renju => {
            const RENJU_BLACK_WINDOW_MASK: u32 = (1 << RENJU_BLACK_WINDOW_LENGTH) - 1;

            let black_context = ((black as u32) << 1 >> start) & RENJU_BLACK_WINDOW_MASK;
            let white_window = (white >> start) & WINDOW_MASK;
            let key = black_context | ((white_window as u32) << RENJU_BLACK_WINDOW_LENGTH);

            RENJU_WINDOW_LUT[key as usize]
        }
        RuleKind::Gomoku | RuleKind::Freestyle => {
            let black_window = (black >> start) & WINDOW_MASK;
            let white_window = (white >> start) & WINDOW_MASK;
            let key = black_window | (white_window << WINDOW_LENGTH);
            let score = WINDOW_LUT[key as usize];

            let neighbors = ((1u32 << start) >> 1) | (1u32 << (start + WINDOW_LENGTH));
            let scoring_stones = if score > 0 { black } else { white };

            if R == RuleKind::Gomoku && scoring_stones as u32 & neighbors != 0 {
                0
            } else {
                score
            }
        }
    }
}

static WINDOW_LUT: [i16; WINDOW_LUT_SIZE] = build_window_lut::<{ RuleKind::Freestyle }, WINDOW_LUT_SIZE>();
static RENJU_WINDOW_LUT: [i16; RENJU_WINDOW_LUT_SIZE] = build_window_lut::<{ RuleKind::Renju }, RENJU_WINDOW_LUT_SIZE>();

const fn build_window_lut<const R: RuleKind, const SIZE: usize>() -> [i16; SIZE] {
    const STONE_VALUES: [i16; WINDOW_LENGTH as usize + 1] = [0, 3, 15, 42, 160, 2400];
    const RENJU_VALUES: [i16; WINDOW_MASK as usize + 1] = [
        0, 10, 0, 16, 0, 19, 8, 60,
        0, 15, 11, 63, 8, 50, 56, 160,
        10, 19, 15, 50, 19, 52, 50, 160,
        16, 50, 63, 160, 60, 160, 160, 2400,
    ];

    let renju = matches!(R, RuleKind::Renju);
    let black_shift = if renju { 1 } else { 0 };
    let white_shift = if renju { RENJU_BLACK_WINDOW_LENGTH } else { WINDOW_LENGTH };
    let neighbor_count = if renju { 4 } else { 1 };
    let mut lut = [0; SIZE];

    const_for!(mask in 0, WINDOW_MASK as usize + 1; {
        let value = if renju {
            RENJU_VALUES[mask]
        } else {
            STONE_VALUES[mask.count_ones() as usize]
        };

        lut[mask << black_shift] = value;

        const_for!(neighbors in 0, neighbor_count; {
            let left = neighbors & 1;
            let right = (neighbors >> 1) << (RENJU_BLACK_WINDOW_LENGTH - 1);
            lut[(mask << white_shift) | left | right] = -value;
        });
    });

    lut
}

const fn build_score_lut<const R: RuleKind>() -> [[i16; pattern_encode::SCORE_LUT_SIZE]; 2] {
    let mut lut = [[0; pattern_encode::SCORE_LUT_SIZE]; 2];

    const_for!(color_idx in 0, Color::ALL.len(); {
        const_for!(threat_idx in 0, ThreatKind::ALL.len(); {
            let threat = ThreatKind::ALL[threat_idx];
            let values = point_values::<R>(threat, Color::ALL[color_idx]);

            const_for!(close_threes in 0, pattern_encode::SUPPORT_COUNT_SIZE; {
                const_for!(potential_fours in 0, pattern_encode::SUPPORT_COUNT_SIZE; {
                    const_for!(potential_threes in 0, pattern_encode::SUPPORT_COUNT_SIZE; {
                        let key = pattern_encode::score_key(threat, close_threes, potential_fours, potential_threes);

                        lut[color_idx][key] = values[close_threes][potential_fours][potential_threes];
                    });
                });
            });
        });
    });

    lut
}

// [close threes; 4][potential fours; 4][potential threes; 4]
type SupportValues = [[[i16; pattern_encode::SUPPORT_COUNT_SIZE]; pattern_encode::SUPPORT_COUNT_SIZE]; pattern_encode::SUPPORT_COUNT_SIZE];

const fn point_values<const R: RuleKind>(threat: ThreatKind, color: Color) -> SupportValues {
    match (R, color) {
        (RuleKind::Renju, Color::Black) => match threat {
            ThreatKind::Quiet => [
                [[0, 3, 71, 62], [6, 93, 165, 22], [117, 281, 50, 382], [167, 462, 528, 660]],
                [[64, 108, 152, 196], [102, 190, 278, 366], [198, 330, 462, 594], [352, 528, 704, 880]],
                [[128, 216, 304, 392], [174, 306, 438, 570], [278, 454, 630, 806], [440, 660, 880, 1100]],
                [[192, 324, 456, 588], [246, 422, 598, 774], [358, 578, 798, 1018], [528, 792, 1056, 1320]],
            ],
            ThreatKind::OpenThree => [
                [[100, 218, 322, 262], [232, 239, 71, 209], [91, 275, 356, 444], [320, 473, 605, 737]],
                [[128, 172, 216, 260], [181, 269, 357, 445], [292, 424, 556, 688], [461, 637, 813, 989]],
                [[224, 312, 400, 488], [285, 417, 549, 681], [404, 580, 756, 932], [581, 801, 1021, 1241]],
                [[320, 452, 584, 716], [389, 565, 741, 917], [516, 736, 956, 1176], [701, 965, 1229, 1493]],
            ],
            ThreatKind::DoubleThree => [
                [[107, 0, 284, 0], [78, 0, 133, 177], [148, 236, 324, 412], [309, 441, 573, 705]],
                [[96, 140, 184, 228], [149, 237, 325, 413], [260, 392, 524, 656], [429, 605, 781, 957]],
                [[192, 280, 368, 456], [253, 385, 517, 649], [372, 548, 724, 900], [549, 769, 989, 1209]],
                [[288, 420, 552, 684], [357, 533, 709, 885], [484, 704, 924, 1144], [669, 933, 1197, 1461]],
            ],
            ThreatKind::ClosedFour => [
                [[78, 435, 630, 715], [309, 723, 868, 277], [628, 649, 424, 512], [486, 541, 673, 805]],
                [[234, 104, 21, 328], [217, 181, 425, 513], [270, 492, 624, 756], [529, 705, 881, 1057]],
                [[292, 380, 468, 556], [353, 485, 617, 749], [472, 648, 824, 1000], [649, 869, 1089, 1309]],
                [[388, 520, 652, 784], [457, 633, 809, 985], [584, 804, 1024, 1244], [769, 1033, 1297, 1561]],
            ],
            ThreatKind::ThreeFour => [
                [[1393, 1561, 1658, 1493], [1674, 1608, 1626, 1670], [1641, 1729, 1817, 1905], [1802, 1934, 2066, 2198]],
                [[45, 507, 1677, 1721], [686, 1730, 1818, 1906], [1753, 1885, 2017, 2149], [1922, 2098, 2274, 2450]],
                [[1685, 1773, 1861, 1949], [1746, 1878, 2010, 2142], [1865, 2041, 2217, 2393], [2042, 2262, 2482, 2702]],
                [[1781, 1913, 2045, 2177], [1850, 2026, 2202, 2378], [1977, 2197, 2417, 2637], [2162, 2426, 2690, 2954]],
            ],
            ThreatKind::ForkFour => [
                [[874, 177, 387, 387], [471, 476, 520, 564], [535, 623, 711, 799], [696, 828, 960, 1092]],
                [[378, 421, 234, 491], [425, 157, 296, 800], [278, 779, 911, 1043], [816, 992, 1168, 1344]],
                [[0, 667, 755, 843], [640, 772, 904, 1036], [759, 935, 1111, 1287], [936, 1156, 1376, 1596]],
                [[675, 807, 939, 1071], [744, 920, 1096, 1272], [871, 1091, 1311, 1531], [1056, 1320, 1584, 1848]],
            ],
            ThreatKind::Five => [
                [[1600, 1600, 1600, 1600], [1645, 1689, 1733, 1777], [1748, 1836, 1924, 2012], [1909, 2041, 2173, 2305]],
                [[1696, 1740, 1784, 1828], [1749, 1837, 1925, 2013], [1860, 1992, 2124, 2256], [2029, 2205, 2381, 2557]],
                [[1792, 1880, 1968, 2056], [1853, 1985, 2117, 2249], [1972, 2148, 2324, 2500], [2149, 2369, 2589, 2809]],
                [[1888, 2020, 2152, 2284], [1957, 2133, 2309, 2485], [2084, 2304, 2524, 2744], [2269, 2533, 2797, 3061]],
            ],
        },
        (RuleKind::Renju, Color::White) => match threat {
            ThreatKind::Quiet => [
                [[0, 11, 39, 30], [18, 113, 155, 14], [151, 265, 46, 382], [165, 462, 528, 660]],
                [[64, 108, 152, 196], [102, 190, 278, 366], [198, 330, 462, 594], [352, 528, 704, 880]],
                [[128, 216, 304, 392], [174, 306, 438, 570], [278, 454, 630, 806], [440, 660, 880, 1100]],
                [[192, 324, 456, 588], [246, 422, 598, 774], [358, 578, 798, 1018], [528, 792, 1056, 1320]],
            ],
            ThreatKind::OpenThree => [
                [[100, 170, 252, 258], [208, 211, 67, 209], [87, 275, 356, 444], [320, 473, 605, 737]],
                [[128, 172, 216, 260], [181, 269, 357, 445], [292, 424, 556, 688], [461, 637, 813, 989]],
                [[224, 312, 400, 488], [285, 417, 549, 681], [404, 580, 756, 932], [581, 801, 1021, 1241]],
                [[320, 452, 584, 716], [389, 565, 741, 917], [516, 736, 956, 1176], [701, 965, 1229, 1493]],
            ],
            ThreatKind::DoubleThree => [
                [[95, 0, 284, 0], [74, 0, 133, 177], [148, 236, 324, 412], [309, 441, 573, 705]],
                [[96, 140, 184, 228], [149, 237, 325, 413], [260, 392, 524, 656], [429, 605, 781, 957]],
                [[192, 280, 368, 456], [253, 385, 517, 649], [372, 548, 724, 900], [549, 769, 989, 1209]],
                [[288, 420, 552, 684], [357, 533, 709, 885], [484, 704, 924, 1144], [669, 933, 1197, 1461]],
            ],
            ThreatKind::ClosedFour => [
                [[110, 407, 610, 715], [341, 715, 868, 277], [630, 649, 424, 512], [486, 541, 673, 805]],
                [[232, 92, 17, 328], [217, 179, 425, 513], [270, 492, 624, 756], [529, 705, 881, 1057]],
                [[292, 380, 468, 556], [353, 485, 617, 749], [472, 648, 824, 1000], [649, 869, 1089, 1309]],
                [[388, 520, 652, 784], [457, 633, 809, 985], [584, 804, 1024, 1244], [769, 1033, 1297, 1561]],
            ],
            ThreatKind::ThreeFour => [
                [[1385, 1557, 1658, 1493], [1674, 1608, 1626, 1670], [1641, 1729, 1817, 1905], [1802, 1934, 2066, 2198]],
                [[45, 507, 1677, 1721], [686, 1730, 1818, 1906], [1753, 1885, 2017, 2149], [1922, 2098, 2274, 2450]],
                [[1685, 1773, 1861, 1949], [1746, 1878, 2010, 2142], [1865, 2041, 2217, 2393], [2042, 2262, 2482, 2702]],
                [[1781, 1913, 2045, 2177], [1850, 2026, 2202, 2378], [1977, 2197, 2417, 2637], [2162, 2426, 2690, 2954]],
            ],
            ThreatKind::ForkFour => [
                [[876, 177, 387, 387], [471, 476, 520, 564], [535, 623, 711, 799], [696, 828, 960, 1092]],
                [[370, 413, 230, 491], [425, 157, 296, 800], [278, 779, 911, 1043], [816, 992, 1168, 1344]],
                [[0, 667, 755, 843], [640, 772, 904, 1036], [759, 935, 1111, 1287], [936, 1156, 1376, 1596]],
                [[675, 807, 939, 1071], [744, 920, 1096, 1272], [871, 1091, 1311, 1531], [1056, 1320, 1584, 1848]],
            ],
            ThreatKind::Five => [
                [[1600, 1600, 1600, 1600], [1645, 1689, 1733, 1777], [1748, 1836, 1924, 2012], [1909, 2041, 2173, 2305]],
                [[1696, 1740, 1784, 1828], [1749, 1837, 1925, 2013], [1860, 1992, 2124, 2256], [2029, 2205, 2381, 2557]],
                [[1792, 1880, 1968, 2056], [1853, 1985, 2117, 2249], [1972, 2148, 2324, 2500], [2149, 2369, 2589, 2809]],
                [[1888, 2020, 2152, 2284], [1957, 2133, 2309, 2485], [2084, 2304, 2524, 2744], [2269, 2533, 2797, 3061]],
            ],
        },
        (RuleKind::Gomoku | RuleKind::Freestyle, _) => match threat {
            ThreatKind::Quiet => [
                [[0, 0, 1, 0], [0, 58, 76, 0], [62, 80, 0, 382], [163, 469, 528, 660]],
                [[64, 108, 152, 196], [102, 190, 278, 366], [198, 330, 462, 594], [352, 528, 704, 880]],
                [[128, 216, 304, 392], [174, 306, 438, 570], [278, 454, 630, 806], [440, 660, 880, 1100]],
                [[192, 324, 456, 588], [246, 422, 598, 774], [358, 578, 798, 1018], [528, 792, 1056, 1320]],
            ],
            ThreatKind::OpenThree => [
                [[5, 30, 54, 223], [161, 126, 56, 209], [8, 272, 356, 444], [320, 473, 605, 737]],
                [[128, 172, 216, 260], [181, 269, 357, 445], [292, 424, 556, 688], [461, 637, 813, 989]],
                [[224, 312, 400, 488], [285, 417, 549, 681], [404, 580, 756, 932], [581, 801, 1021, 1241]],
                [[320, 452, 584, 716], [389, 565, 741, 917], [516, 736, 956, 1176], [701, 965, 1229, 1493]],
            ],
            ThreatKind::DoubleThree => [
                [[0, 0, 284, 0], [68, 0, 133, 177], [148, 236, 324, 412], [309, 441, 573, 705]],
                [[96, 140, 184, 228], [149, 237, 325, 413], [260, 392, 524, 656], [429, 605, 781, 957]],
                [[192, 280, 368, 456], [253, 385, 517, 649], [372, 548, 724, 900], [549, 769, 989, 1209]],
                [[288, 420, 552, 684], [357, 533, 709, 885], [484, 704, 924, 1144], [669, 933, 1197, 1461]],
            ],
            ThreatKind::ClosedFour => [
                [[100, 403, 539, 714], [321, 706, 860, 277], [694, 649, 424, 512], [486, 541, 673, 805]],
                [[222, 83, 0, 328], [126, 174, 425, 513], [270, 492, 624, 756], [529, 705, 881, 1057]],
                [[292, 380, 468, 556], [353, 485, 617, 749], [472, 648, 824, 1000], [649, 869, 1089, 1309]],
                [[388, 520, 652, 784], [457, 633, 809, 985], [584, 804, 1024, 1244], [769, 1033, 1297, 1561]],
            ],
            ThreatKind::ThreeFour => [
                [[1457, 1600, 1658, 1493], [1667, 1608, 1626, 1670], [1641, 1729, 1817, 1905], [1802, 1934, 2066, 2198]],
                [[0, 507, 1677, 1721], [686, 1730, 1818, 1906], [1753, 1885, 2017, 2149], [1922, 2098, 2274, 2450]],
                [[1685, 1773, 1861, 1949], [1746, 1878, 2010, 2142], [1865, 2041, 2217, 2393], [2042, 2262, 2482, 2702]],
                [[1781, 1913, 2045, 2177], [1850, 2026, 2202, 2378], [1977, 2197, 2417, 2637], [2162, 2426, 2690, 2954]],
            ],
            ThreatKind::ForkFour => [
                [[822, 177, 387, 387], [471, 476, 520, 564], [535, 623, 711, 799], [696, 828, 960, 1092]],
                [[259, 215, 155, 491], [338, 123, 296, 800], [278, 779, 911, 1043], [816, 992, 1168, 1344]],
                [[0, 667, 755, 843], [640, 772, 904, 1036], [759, 935, 1111, 1287], [936, 1156, 1376, 1596]],
                [[675, 807, 939, 1071], [744, 920, 1096, 1272], [871, 1091, 1311, 1531], [1056, 1320, 1584, 1848]],
            ],
            ThreatKind::Five => [
                [[1600, 1600, 1600, 1600], [1645, 1689, 1733, 1777], [1748, 1836, 1924, 2012], [1909, 2041, 2173, 2305]],
                [[1696, 1740, 1784, 1828], [1749, 1837, 1925, 2013], [1860, 1992, 2124, 2256], [2029, 2205, 2381, 2557]],
                [[1792, 1880, 1968, 2056], [1853, 1985, 2117, 2249], [1972, 2148, 2324, 2500], [2149, 2369, 2589, 2809]],
                [[1888, 2020, 2152, 2284], [1957, 2133, 2309, 2485], [2084, 2304, 2524, 2744], [2269, 2533, 2797, 3061]],
            ],
        },
    }
}
