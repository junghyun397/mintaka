use crate::eval::pattern_ordering;
use crate::movegen::move_list::{EndgameMoveList, MainMoveEntry, MainMoveList};
use crate::search_endgame::EndgameSearchKind;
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

pub const TT_MOVE_SCORE: i16 = Score::MATE.value_i32() as i16 - 300;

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

pub fn generate_moves<const R: RuleKind>(
    buffer: &mut MainMoveList,
    td: &mut ThreadData<R, impl ThreadType>,
    state: &GameState<R>,
    field: Bitfield,
    use_policy: bool,
) {
    #[cfg(feature = "neural-eval")]
    let policy = use_policy.then(|| td.evaluator.policy(&state.board));
    #[cfg(not(feature = "neural-eval"))]
    let _ = use_policy;

    let history = td.ht.view(state);
    let killers = td.killers[td.ply];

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

        let ordering_score = base + bonus_history + killer_bonus;

        buffer.push(ordering_score, MainMoveEntry {
            pos,
            history_score: main_history,
            policy_score: policy_score.unwrap_or_default(),
            is_quiet: is_quiet(&state.board, pos),
        });
    }
}

pub fn generate_fork_four_responses<const R: RuleKind>(board: &Board<R>, threats: Bitfield) -> Bitfield {
    let mut blocks = threats | board.patterns.indexes[!board.player].fours();

    for attack in threats.iter_hot_pos() {
        if let Some(responses) = search_statics::find_fork_four_responses(board, attack) {
            blocks &= responses;

            if blocks.is_empty() {
                break;
            }
        }
    }

    (blocks | board.patterns.indexes[board.player].closed_fours) & board.legal_field(board.player)
}

pub fn generate_three_four_responses<const R: RuleKind>(board: &Board<R>, three_fours: Bitfield) -> Option<Bitfield> {
    let counters = three_fours.iter_hot_pos()
        .filter_map(|attack| search_statics::find_three_four_response::<R, true>(board, !board.player, attack))
        .map(|defense| search_statics::find_four_extensions_from(board, board.player, defense))
        .reduce(|a, b| a | b)?;

    let mut responses = counters | three_fours
        | board.patterns.indexes[!board.player].open_threes
        | board.patterns.indexes[!board.player].fours()
        | board.patterns.indexes[board.player].closed_fours;

    for threat in three_fours.iter_hot_pos() {
        let pattern = board.patterns.field[!board.player][threat.idx_usize()];

        for direction in pattern.iter_three_directions() {
            let slice = board.slices.access_slice_unchecked(direction, threat);
            let index = slice.calculate_slice_idx(direction, threat);
            let mut blocks = match !board.player {
                Color::Black => slice.three_blocks::<R, { Color::Black }>(index),
                Color::White => slice.three_blocks::<R, { Color::White }>(index),
            };

            while let Some(offset) = blocks.lowest_one() {
                responses.set(slice.start_pos.directional_offset_unchecked(direction, offset as isize));
                blocks &= blocks - 1;
            }
        }
    }

    Some(responses & board.legal_field(board.player))
}

pub fn generate_forbidden_fork_responses<const R: RuleKind>(board: &Board<R>, forbidden_forks: Bitfield) -> Bitfield {
    Bitfield::ZERO_FILLED
}

pub fn generate_full_endgame_moves<const R: RuleKind, const T: EndgameSearchKind, const FULL_GEN: bool>(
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

pub fn is_quiet<const R: RuleKind>(board: &Board<R>, pos: Pos) -> bool {
    !board.patterns.field[board.player][pos.idx_usize()].is_tactical()
        && !board.patterns.field[!board.player][pos.idx_usize()].has_open_three()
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
