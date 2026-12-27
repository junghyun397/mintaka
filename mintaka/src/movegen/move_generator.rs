use crate::eval::pattern_ordering;
use crate::game_state::GameState;
use crate::movegen::move_list::{EndgameMoveEntry, EndgameMoveList, MainMoveEntry, MainMoveList};
use crate::params;
use crate::search_endgame::EndgameSearchKind;
use crate::search_shape::{three_blocks, winning_three_four_response};
use crate::thread_data::ThreadData;
use crate::thread_type::ThreadType;
use rusty_renju::bitfield::{Bitfield, build_imprint_mask_lut};
use rusty_renju::board::Board;
use rusty_renju::notation::color::Color;
use rusty_renju::notation::direction::Direction;
use rusty_renju::notation::pos;
use rusty_renju::notation::pos::Pos;
use rusty_renju::notation::rule::RuleKind;
use rusty_renju::notation::score::Score;
use rusty_renju::pattern;
use rusty_renju::slice::Slice;
use rusty_renju::utils::empty::Empty;

pub const TT_MOVE_SCORE: i16 = Score::MATE.value_i32() as i16 - 300;

#[cfg(feature = "neural-eval")]
const POLICY_WEIGHT: i16 = (params::ORDERING_UNIT / 32) as i16;

pub fn three_four_responses<const R: RuleKind>(board: &Board<R>, threats: Bitfield) -> Option<Bitfield> {
    let counters = threats.iter_hot_pos()
        .filter_map(|attack| winning_three_four_response::<R, true>(board, attack))
        .map(|defense| match board.player {
            Color::Black => counter_four_responses::<R, { Color::Black }>(board, defense),
            Color::White => counter_four_responses::<R, { Color::White }>(board, defense),
        })
        .reduce(|a, b| a | b)?;

    let attacks = &board.patterns.indexes[!board.player];
    let mut responses = counters | threats | attacks.open_threes | attacks.fours()
        | board.patterns.indexes[board.player].closed_fours;

    for threat in threats.iter_hot_pos() {
        let pattern = board.patterns.field[!board.player][threat.idx_usize()];

        for direction in pattern.iter_three_directions() {
            let slice = board.slices.access_slice_unchecked(direction, threat);
            let index = slice.calculate_slice_idx(direction, threat);
            let mut blocks = match !board.player {
                Color::Black => three_blocks::<R, { Color::Black }>(slice, index),
                Color::White => three_blocks::<R, { Color::White }>(slice, index),
            };

            while blocks != 0 {
                let offset = blocks.trailing_zeros() as isize;
                responses.set(slice.start_pos.directional_offset_unchecked(direction, offset));
                blocks &= blocks - 1;
            }
        }
    }

    Some(responses & board.legal_field(board.player))
}

fn counter_four_responses<const R: RuleKind, const C: Color>(board: &Board<R>, defense: Pos) -> Bitfield {
    let slices = &board.slices;
    let horizontal = slices.horizontal_slices[defense.row_usize()];
    let vertical = slices.vertical_slices[defense.col_usize()];

    let mut responses = counter_four_responses_in_slice::<R, C, { Direction::Horizontal }>(horizontal, defense)
        | counter_four_responses_in_slice::<R, C, { Direction::Vertical }>(vertical, defense);

    if let Some(slice) = slices.ascending_slice(defense) {
        responses |= counter_four_responses_in_slice::<R, C, { Direction::Ascending }>(*slice, defense);
    }

    if let Some(slice) = slices.descending_slice(defense) {
        responses |= counter_four_responses_in_slice::<R, C, { Direction::Descending }>(*slice, defense);
    }

    responses & !board.hot_field
}

fn counter_four_responses_in_slice<const R: RuleKind, const C: Color, const D: Direction>(
    mut slice: Slice, defense: Pos,
) -> Bitfield {
    let index = slice.calculate_slice_idx(D, defense);
    slice.set_mut(C, index as u8);

    let patterns = slice.calculate_slice_pattern::<R, C>().patterns;
    let mut responses = Bitfield::ZERO_FILLED;

    for index in 0 .. slice.length {
        let bits = (patterns >> (index as usize * 8)) as u8;
        if bits & pattern::ANY_FOUR != 0 {
            responses.set(slice.start_pos.directional_offset_unchecked(D, index as isize));
        }
    }

    responses
}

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

pub fn generate_full_endgame_moves<const R: RuleKind, const T: EndgameSearchKind>(
    state: &GameState<R>,
) -> EndgameMoveList {
    let mut moves = EndgameMoveList::empty();

    let indexes = &state.board.patterns.indexes[state.board.player];
    let mut field = indexes.fours();

    if T == EndgameSearchKind::VCT {
        field |= indexes.open_threes;
    }

    for pos in field.iter_hot_pos() {
        moves.push(EndgameMoveEntry { pos, score: 0 });
    }

    moves
}

pub fn generate_endgame_moves<const R: RuleKind, const T: EndgameSearchKind, const FILTER: u8>(
    state: &GameState<R>,
    recent_four: Pos,
) -> EndgameMoveList {
    let mut moves = EndgameMoveList::empty();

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

        moves.push(EndgameMoveEntry {
            pos,
            score: pattern_ordering::score(&state.board, pos),
        });
    }

    moves
}

pub fn is_quiet<const R: RuleKind>(board: &Board<R>, pos: Pos) -> bool {
    !board.patterns.field[board.player][pos.idx_usize()].is_tactical()
        && !board.patterns.field[!board.player][pos.idx_usize()].has_open_three()
}

pub fn generate_moves<const R: RuleKind, const ON_THREAT: bool>(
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

    let color = state.board.player;
    let player_patterns = &state.board.patterns.field[color];
    let opponent_patterns = &state.board.patterns.field[!color];

    let history = td.ht.view(state);
    let killers = td.killers[td.ply];

    for pos in field.iter_hot_pos() {
        let idx = pos.idx_usize();
        let player_pattern = player_patterns[idx];

        let (main_history, bonus_history) = if !ON_THREAT || player_pattern.has_closed_four() {
            history.score(pos, player_pattern, opponent_patterns[idx])
        } else {
            Default::default()
        };

        #[cfg(feature = "neural-eval")]
        let policy_score = policy.as_ref().map(|policy| POLICY_WEIGHT * policy.score(pos));
        #[cfg(not(feature = "neural-eval"))]
        let policy_score: Option<i16> = None;

        let base = policy_score.unwrap_or_else(|| pattern_ordering::score(&state.board, pos));
        let killer_bonus = if killers.contains(&pos.into()) { params::KILLER_BONUS } else { 0 };

        buffer.push(MainMoveEntry {
            pos,
            ordering_score: base + bonus_history + killer_bonus,
            history_score: main_history,
            is_quiet: is_quiet(&state.board, pos),
        });
    }
}
