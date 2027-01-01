use crate::eval::pattern_ordering;
use crate::movegen::move_list::{EndgameMoveList, MainMoveEntry, MainMoveList, ThreatResponse};
use crate::search_endgame::EndgameSearchKind;
use crate::search_statics::ForbiddenFork;
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use crate::{params, search_statics};
use rusty_renju::bitfield::{Bitfield, build_imprint_mask_lut};
use rusty_renju::board::Board;
use rusty_renju::game_state::GameState;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::pos;
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::Score;
use rusty_renju::{pattern, slice_statics};

pub const TT_MOVE_SCORE: i16 = Score::MATE.value_i32() as i16 - 300;
const THREAT_RESPONSE_BONUSES: (i16, i16, i16) = (128, 32, 48);
const THREAT_RESPONSE_POLICY_BONUSES: (i16, i16, i16) = (96, 16, 16);

#[cfg(feature = "neural-eval")]
const POLICY_WEIGHT: i16 = (params::ORDERING_UNIT / 32) as i16;

pub fn movegen_mask(pos: Pos) -> Bitfield {
    MOVEGEN_IMPRINT_MASK_LUT[pos.idx_usize()]
}

pub fn build_movegen_field(hot_field: &Bitfield) -> Bitfield {
    let mut field = Bitfield::unit(pos::CENTER);

    for pos in hot_field.iter_hot_pos() {
        field |= movegen_mask(pos);
    }

    field
}

pub fn is_quiet<const R: RuleKind>(board: &Board<R>, pos: Pos) -> bool {
    !board.patterns.field[board.player][pos.idx_usize()].is_tactical()
        && !board.patterns.field[!board.player][pos.idx_usize()].has_open_three()
}

pub fn generate_moves<const R: RuleKind>(
    buffer: &mut MainMoveList,
    td: &mut ThreadData<R, impl ThreadType>,
    state: &GameState<R>,
    threat_responses: &Option<ThreatResponse>,
    use_policy: bool,
) {
    let field = threat_responses
        .as_ref()
        .map(ThreatResponse::all)
        .unwrap_or_else(|| td.movegen_field() & state.board.legal_field(state.board.player));

    #[cfg(feature = "neural-eval")]
    let policy = use_policy.then(|| td.evaluator.policy(&state.board));

    let history = td.ht.view(state);
    let killers = td.killers[td.ply];

    let (single_primary_bonus, multi_primary_bonus, secondary_bonus) = if cfg!(feature = "neural-eval") && use_policy {
        THREAT_RESPONSE_POLICY_BONUSES
    } else {
        THREAT_RESPONSE_BONUSES
    };

    let primary_bonus = match threat_responses {
        Some(responses) if responses.primary().count_hots() == 1 => single_primary_bonus,
        _ => multi_primary_bonus,
    };

    for pos in field.iter_hot_pos() {
        #[cfg(feature = "neural-eval")]
        let policy_score = policy.as_ref().map(|policy| POLICY_WEIGHT * policy.score(pos));
        #[cfg(not(feature = "neural-eval"))]
        let policy_score: Option<i16> = None;

        let base = policy_score.unwrap_or_else(|| pattern_ordering::score(&state.board, pos));

        let (main_history, bonus_history) = history.score(
            pos,
            state.board.patterns.field[state.board.player][pos.idx_usize()],
            state.board.patterns.field[!state.board.player][pos.idx_usize()]
        );

        let killer_bonus = if killers.contains(&pos.into()) { params::KILLER_BONUS } else { 0 };

        let response_bonus = match threat_responses {
            Some(responses) if responses.direct.is_hot(pos) => {
                if responses.attacks.is_hot(pos) { primary_bonus } else { secondary_bonus }
            }
            _ => 0,
        };

        let ordering_score = base + bonus_history + killer_bonus + response_bonus;

        buffer.push(ordering_score, MainMoveEntry {
            pos,
            history_score: main_history,
            policy_score: policy_score.unwrap_or_default(),
            is_quiet: is_quiet(&state.board, pos),
        });
    }
}

pub fn generate_all_endgame_moves<const R: RuleKind, const T: EndgameSearchKind, const FULL_GEN: bool>(
    buffer: &mut EndgameMoveList,
    state: &GameState<R>,
    recent_pos: Pos,
) {
    let indexes = &state.board.patterns.indexes[state.board.player];
    let mut field = indexes.fours();

    if T == EndgameSearchKind::VCT {
        field |= indexes.open_threes;
    }

    let near_field = field & ENDGAME_MOVEGEN_COMPACT_MASK_LUT[recent_pos.idx_usize()];

    for pos in field.iter_hot_pos() {
        if FULL_GEN
            || near_field.is_hot(pos)
            || state.board.patterns.field[state.board.player][pos.idx_usize()].has_potential_four()
        {
            buffer.push(pattern_ordering::score_endgame::<R, T>(&state.board, pos), pos);
        }
    }
}

pub fn generate_endgame_moves<const R: RuleKind, const T: EndgameSearchKind, const FILTER: u8>(
    buffer: &mut EndgameMoveList,
    state: &GameState<R>,
    recent_four: Pos,
) {
    let indexes = &state.board.patterns.indexes[state.board.player];
    let mut field = indexes.fours();

    if T == EndgameSearchKind::VCT {
        field |= indexes.open_threes;
    }

    field &= ENDGAME_MOVEGEN_IMPRINT_MASK_LUT[recent_four.idx_usize()];

    for pos in field.iter_hot_pos() {
        if FILTER != 0
            && !state.board.patterns.field[state.board.player][pos.idx_usize()].has::<FILTER>()
        {
            continue;
        }

        buffer.push(pattern_ordering::score_endgame::<R, T>(&state.board, pos), pos);
    }
}

pub fn generate_fork_four_responses<const R: RuleKind>(board: &Board<R>, threats: Bitfield) -> Option<ThreatResponse> {
    let mut attacks = Bitfield::ZERO_FILLED;
    let mut direct = board.patterns.indexes[!board.player].fours();

    for attack in threats.iter_hot_pos() {
        if let Some(responses) = search_statics::find_fork_four_responses(board, attack) {
            attacks.set(attack);
            direct &= responses;

            if direct.is_empty() {
                break;
            }
        }
    }

    if attacks.is_empty() {
        return None;
    }

    Some(ThreatResponse::build(board, attacks, direct))
}

pub fn generate_three_four_responses<const R: RuleKind>(board: &Board<R>, three_fours: Bitfield) -> Option<ThreatResponse> {
    let mut attacks = Bitfield::ZERO_FILLED;
    let mut direct = Bitfield::LEGAL_MASK;

    for attack in three_fours.iter_hot_pos() {
        if let Some(responses) = three_four_blocks(board, attack) {
            attacks.set(attack);
            direct &= responses;

            if direct.is_empty() {
                break;
            }
        }
    }

    if attacks.is_empty() {
        return None;
    }

    ThreatResponse::build(board, attacks, direct).ok()
}

fn three_four_blocks<const R: RuleKind>(board: &Board<R>, attack: Pos) -> Option<Bitfield> {
    let defense = search_statics::find_three_four_response::<R, true>(board, !board.player, attack)?;
    let mut responses = search_statics::find_four_extensions_from(board, board.player, defense);

    responses.set(attack);
    responses.set(defense);

    for direction in board.patterns.field[!board.player][attack.idx_usize()].iter_three_directions() {
        let slice = board.slices.access_slice_unchecked(direction, attack);
        let index = slice.calculate_slice_idx(direction, attack);

        let mut blocks = match !board.player {
            Color::Black => slice.three_blocks::<R, { Color::Black }>(index),
            Color::White => slice.three_blocks::<R, { Color::White }>(index),
        };

        while let Some(offset) = blocks.lowest_one() {
            blocks &= blocks - 1;
            responses.set(slice.start_pos.directional_offset_unchecked(direction, offset as isize));
        }
    }

    Some(responses)
}

pub fn generate_forbidden_fork_responses<const R: RuleKind>(board: &Board<R>, forbidden_forks: Bitfield) -> Option<ThreatResponse> {
    let mut attacks = Bitfield::ZERO_FILLED;
    let mut direct = Bitfield::LEGAL_MASK;

    for pos in forbidden_forks.iter_hot_pos() {
        let (attack, fork) = search_statics::find_forbidden_attack(board, pos)?;
        attacks.set(attack);

        let mut responses = Bitfield::unit(attack);

        match fork {
            ForbiddenFork::Overline => (),
            ForbiddenFork::DoubleFour => {
                let black_pattern = board.patterns.field[Color::Black][pos.idx_usize()];
                let white_pattern = board.patterns.field[Color::White][pos.idx_usize()];

                for direction in black_pattern.iter_complex_directions::<{ pattern::ANY_FOUR }>() {
                    if black_pattern.has_at::<{ pattern::OPEN_FOUR }>(direction)
                        && !white_pattern.has_at::<{ pattern::CLOSED_FOUR_SINGLE }>(direction)
                    {
                        continue;
                    }

                    let slice = board.slices.access_slice_unchecked(direction, pos);
                    let index = slice.calculate_slice_idx(direction, pos);
                    let mut releases = slice.black_four_releases(index);

                    while let Some(offset) = releases.lowest_one() {
                        releases &= releases - 1;
                        responses.set(slice.start_pos.directional_offset_unchecked(direction, offset as isize));
                    }
                }
            }
            ForbiddenFork::DoubleThree { open_four_extensions } => {
                for (three_direction, mut extension) in open_four_extensions {
                    let mut pattern = board.patterns.field[Color::Black][extension.idx_usize()];
                    if pattern.has_open_threes() {
                        return None;
                    }

                    let slice = board.slices.access_slice_unchecked(three_direction, pos);
                    let forbidden_idx = slice.calculate_slice_idx(three_direction, pos);
                    let mut releases = slice.three_blocks::<R, { Color::Black }>(forbidden_idx);

                    if let Some(other) = search_statics::find_black_four_extension(
                        board, pos, three_direction, |other| other != extension,
                    ) {
                        let other_pattern = board.patterns.field[Color::Black][other.idx_usize()];
                        if pattern.has_potential_four()
                            && !other_pattern.has_open_threes()
                            && !other_pattern.has_potential_four()
                        {
                            extension = other;
                            pattern = other_pattern;
                        }
                    } else {
                        let extension_idx = slice.calculate_slice_idx(three_direction, extension);
                        let ends = releases & slice.three_blocks::<R, { Color::Black }>(extension_idx);
                        releases = (ends | ends << 1 | ends >> 1 | 1 << extension_idx) & !slice.solid();
                    }

                    while let Some(offset) = releases.lowest_one() {
                        releases &= releases - 1;
                        responses.set(slice.start_pos.directional_offset_unchecked(three_direction, offset as isize));
                    }

                    for direction in pattern.iter_directions::<{ pattern::POTENTIAL_FOUR }>() {
                        if direction != three_direction {
                            board.add_four_extensions(Color::Black, extension, direction, &mut responses);
                        }
                    }

                    for (direction, line) in board.slices.simulate_set_slices(Color::Black, extension) {
                        if line.count_ones() < 5 || direction == three_direction {
                            continue;
                        }

                        let slice = board.slices.access_slice_unchecked(direction, extension);
                        let mut overlines = slice_statics::match_overline_positions(line, slice.blocks::<{ Color::Black }>());

                        while let Some(offset) = overlines.lowest_one() {
                            overlines &= overlines - 1;
                            responses.set(slice.start_pos.directional_offset_unchecked(direction, offset as isize));
                        }
                    }
                }
            }
        }

        direct &= responses;
    }

    ThreatResponse::build(board, attacks, direct).ok()
}

static MOVEGEN_IMPRINT_MASK_LUT: [Bitfield; pos::BOARD_SIZE] = build_imprint_mask_lut([
    0b100010001,
    0b011111110,
    0b011111110,
    0b011111110,
    0b111101111,
    0b011111110,
    0b011111110,
    0b011111110,
    0b100010001,
]);

static ENDGAME_MOVEGEN_COMPACT_MASK_LUT: [Bitfield; pos::BOARD_SIZE] = build_imprint_mask_lut([
    0b10101,
    0b01110,
    0b11011,
    0b01110,
    0b10101,
]);

static ENDGAME_MOVEGEN_IMPRINT_MASK_LUT: [Bitfield; pos::BOARD_SIZE] = build_imprint_mask_lut([
    0b100010001,
    0b010010010,
    0b001111100,
    0b001111100,
    0b111101111,
    0b001111100,
    0b001111100,
    0b010010010,
    0b100010001,
]);
